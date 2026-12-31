//go:build darwin

package main

import (
	"context"
	"net"
	"net/netip"
	"testing"
	"time"
)

type ferryTestPacket struct {
	payload []byte
	addr    net.Addr
}
type ferryTestWire struct {
	in, out chan ferryTestPacket
	closed  chan struct{}
}

func (w *ferryTestWire) ReadFrom(buf []byte) (int, net.Addr, error) {
	select {
	case <-w.closed:
		return 0, nil, net.ErrClosed
	case p := <-w.in:
		return copy(buf, p.payload), p.addr, nil
	}
}
func (w *ferryTestWire) WriteTo(buf []byte, addr net.Addr) (int, error) {
	select {
	case <-w.closed:
		return 0, net.ErrClosed
	case w.out <- ferryTestPacket{append([]byte(nil), buf...), addr}:
		return len(buf), nil
	}
}
func (w *ferryTestWire) LocalAddr() net.Addr              { return &net.UDPAddr{} }
func (w *ferryTestWire) Close() error                     { close(w.closed); return nil }
func (w *ferryTestWire) SetDeadline(time.Time) error      { return nil }
func (w *ferryTestWire) SetReadDeadline(time.Time) error  { return nil }
func (w *ferryTestWire) SetWriteDeadline(time.Time) error { return nil }

func TestDarwinFerryServerInitiatedMediaAndPeerIsolation(t *testing.T) {
	if darwinFerryLocalIP() == nil {
		t.Skip("no active physical IPv4")
	}
	control, err := darwinFerryControl()
	if err != nil {
		t.Fatal(err)
	}
	native, err := net.ListenUDP("udp4", &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1)})
	if err != nil {
		t.Fatal(err)
	}
	defer native.Close()
	port := native.LocalAddr().(*net.UDPAddr).Port
	w := &ferryTestWire{in: make(chan ferryTestPacket, 4), out: make(chan ferryTestPacket, 4), closed: make(chan struct{})}
	defer w.Close()
	r := &darwinFerryRelay{ctx: context.Background(), control: control, ports: map[int]net.PacketConn{port: w}}
	defer r.Close()
	peer := netip.MustParseAddr("100.64.1.10")
	other := netip.MustParseAddr("100.64.1.11")
	lease := r.acquire(peer)
	if lease == nil {
		t.Fatal("unable to reserve local fixed UDP port")
	}
	if r.acquire(other) != nil {
		t.Fatal("different peer obtained existing media lease")
	}
	go r.tailnetToLocal(port, w)
	// Native server sends the first UDP packet, before any client UDP
	// probe. The old request/response-only relay could not do this.
	_, err = native.WriteToUDP([]byte("native media"), &net.UDPAddr{IP: lease.localIP, Port: port})
	if err != nil {
		t.Fatal(err)
	}
	select {
	case p := <-w.out:
		if string(p.payload) != "native media" || p.addr.String() != netip.AddrPortFrom(peer, uint16(port)).String() {
			t.Fatalf("wrong native media destination: %v", p.addr)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("native first packet was not relayed")
	}
	w.in <- ferryTestPacket{[]byte("other"), net.UDPAddrFromAddrPort(netip.AddrPortFrom(other, uint16(port)))}
	w.in <- ferryTestPacket{[]byte("peer"), net.UDPAddrFromAddrPort(netip.AddrPortFrom(peer, uint16(port)))}
	_ = native.SetReadDeadline(time.Now().Add(2 * time.Second))
	buf := make([]byte, 32)
	n, src, err := native.ReadFromUDP(buf)
	if err != nil || string(buf[:n]) != "peer" || src.Port != port || !src.IP.Equal(lease.localIP) {
		t.Fatalf("wrong client return packet: n=%d src=%v err=%v", n, src, err)
	}
	r.release(lease)
	if r.lease != nil {
		t.Fatal("lease was not released")
	}
	if lease2 := r.acquire(other); lease2 == nil {
		t.Fatal("new peer cannot acquire after cleanup")
	} else {
		r.release(lease2)
	}
}
