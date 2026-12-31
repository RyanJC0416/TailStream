//go:build darwin

package main

import (
	"context"
	"fmt"
	"io"
	"net"
	"net/netip"
	"strings"
	"sync"
	"syscall"
	"time"

	"golang.org/x/sys/unix"
	"tailscale.com/tsnet"
)

// Apple Screen Sharing negotiates media over TCP, then sends from a fixed
// UDP port to the same port on the TCP peer's IP. A 127.0.0.1 -> 127.0.0.1
// TCP proxy makes avconferenced send UDP to itself. Use a distinct local
// source address, with every local socket bound to lo0 (not the LAN).
// Only the peer that owns a live tailnet TCP connection gets media.
type darwinFerryLease struct {
	peer    netip.Addr
	localIP net.IP
	sockets map[int]*net.UDPConn
	refs    int
}

type darwinFerryRelay struct {
	ctx     context.Context
	mu      sync.Mutex
	lease   *darwinFerryLease
	ports   map[int]net.PacketConn
	control func(string, string, syscall.RawConn) error
}

func darwinFerryControl() (func(string, string, syscall.RawConn) error, error) {
	lo, err := net.InterfaceByName("lo0")
	if err != nil {
		return nil, err
	}
	return func(_, _ string, raw syscall.RawConn) error {
		var sockErr error
		if err := raw.Control(func(fd uintptr) {
			sockErr = unix.SetsockoptInt(int(fd), unix.IPPROTO_IP, unix.IP_BOUND_IF, lo.Index)
		}); err != nil {
			return err
		}
		return sockErr
	}, nil
}

// Choose a real local IPv4, never a VPN/tailnet address. It is used only
// as the TCP peer identity and with lo0-bound UDP sockets.
func darwinFerryLocalIP() net.IP {
	ifaces, err := net.Interfaces()
	if err != nil {
		return nil
	}
	for _, iface := range ifaces {
		if !strings.HasPrefix(iface.Name, "en") || iface.Flags&net.FlagUp == 0 || iface.Flags&net.FlagLoopback != 0 {
			continue
		}
		addrs, _ := iface.Addrs()
		for _, addr := range addrs {
			ip, _, err := net.ParseCIDR(addr.String())
			if err == nil && ip.To4() != nil && !ip.IsLoopback() && !ip.IsLinkLocalUnicast() && !ip.IsUnspecified() {
				return ip.To4()
			}
		}
	}
	return nil
}

func (r *darwinFerryRelay) acquire(peer netip.Addr) *darwinFerryLease {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.ctx.Err() != nil || !peer.Is4() {
		return nil
	}
	if r.lease != nil {
		if r.lease.peer != peer {
			return nil
		}
		r.lease.refs++
		return r.lease
	}
	localIP := darwinFerryLocalIP()
	if localIP == nil {
		return nil
	}
	lease := &darwinFerryLease{peer: peer, localIP: localIP, sockets: make(map[int]*net.UDPConn), refs: 1}
	lc := net.ListenConfig{Control: r.control}
	for port := range r.ports {
		c, err := lc.ListenPacket(r.ctx, "udp4", net.JoinHostPort(localIP.String(), fmt.Sprint(port)))
		if err != nil {
			for _, conn := range lease.sockets {
				_ = conn.Close()
			}
			return nil
		}
		lease.sockets[port] = c.(*net.UDPConn)
	}
	r.lease = lease
	for port, conn := range lease.sockets {
		go r.localToTailnet(lease, port, conn)
	}
	return lease
}

func (r *darwinFerryRelay) release(lease *darwinFerryLease) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.lease != lease {
		return
	}
	lease.refs--
	if lease.refs == 0 {
		r.lease = nil
		for _, c := range lease.sockets {
			_ = c.Close()
		}
	}
}

func (r *darwinFerryRelay) Close() error {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.lease != nil {
		for _, c := range r.lease.sockets {
			_ = c.Close()
		}
		r.lease = nil
	}
	return nil
}

func (r *darwinFerryRelay) localToTailnet(lease *darwinFerryLease, port int, local *net.UDPConn) {
	buf := make([]byte, 65535)
	for {
		n, src, err := local.ReadFromUDPAddrPort(buf)
		if err != nil {
			return
		}
		// Only native loopback service media from the actual negotiated port
		// can leave this relay. Never forward arbitrary LAN packets.
		if src.Addr().Unmap() != netip.MustParseAddr("127.0.0.1") || src.Port() != uint16(port) {
			continue
		}
		r.mu.Lock()
		active := r.lease == lease
		r.mu.Unlock()
		if !active {
			return
		}
		_, _ = r.ports[port].WriteTo(buf[:n], net.UDPAddrFromAddrPort(netip.AddrPortFrom(lease.peer, uint16(port))))
	}
}

func (r *darwinFerryRelay) tailnetToLocal(port int, pc net.PacketConn) {
	buf := make([]byte, 65535)
	target := &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1), Port: port}
	for {
		n, src, err := pc.ReadFrom(buf)
		if err != nil {
			return
		}
		addr, err := netip.ParseAddrPort(src.String())
		if err != nil || addr.Port() != uint16(port) {
			continue
		}
		r.mu.Lock()
		lease := r.lease
		var local *net.UDPConn
		if lease != nil && lease.peer == addr.Addr().Unmap() {
			local = lease.sockets[port]
		}
		r.mu.Unlock()
		if local != nil {
			_, _ = local.WriteToUDP(buf[:n], target)
		}
	}
}

func (r *darwinFerryRelay) serveTCP(ln net.Listener) {
	for {
		c, err := ln.Accept()
		if err != nil {
			return
		}
		go r.forwardTCP(c)
	}
}

func (r *darwinFerryRelay) forwardTCP(c net.Conn) {
	defer c.Close()
	peer, err := netip.ParseAddrPort(c.RemoteAddr().String())
	if err != nil {
		return
	}
	lease := r.acquire(peer.Addr().Unmap())
	dialer := &net.Dialer{}
	if lease != nil {
		defer r.release(lease)
		dialer.LocalAddr = &net.TCPAddr{IP: lease.localIP}
		dialer.Control = r.control
	}
	dctx, cancel := context.WithTimeout(r.ctx, 10*time.Second)
	up, err := dialer.DialContext(dctx, "tcp4", "127.0.0.1:5900")
	cancel()
	if err != nil {
		return
	}
	defer up.Close()
	done := make(chan struct{}, 2)
	go func() { _, _ = io.Copy(up, c); done <- struct{}{} }()
	go func() { _, _ = io.Copy(c, up); done <- struct{}{} }()
	select {
	case <-done:
	case <-r.ctx.Done():
	}
}

func startDarwinFerryBridge(ctx context.Context, srv *tsnet.Server, ip netip.Addr, hb *hostBridgeSession, ports []int) error {
	control, err := darwinFerryControl()
	if err != nil {
		return fmt.Errorf("native media loopback restriction: %w", err)
	}
	r := &darwinFerryRelay{ctx: ctx, ports: make(map[int]net.PacketConn), control: control}
	hb.closers = append(hb.closers, r)
	for _, port := range ports {
		pc, err := srv.ListenPacket("udp4", net.JoinHostPort(ip.String(), fmt.Sprint(port)))
		if err != nil {
			return fmt.Errorf("native UDP %d: %w", port, err)
		}
		r.ports[port] = pc
		hb.closers = append(hb.closers, pc)
	}
	for port, pc := range r.ports {
		go r.tailnetToLocal(port, pc)
	}
	ln, err := srv.Listen("tcp4", net.JoinHostPort(ip.String(), "5900"))
	if err != nil {
		return fmt.Errorf("native TCP 5900: %w", err)
	}
	hb.closers = append(hb.closers, ln)
	go r.serveTCP(ln)
	return nil
}
