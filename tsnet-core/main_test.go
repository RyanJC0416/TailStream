package main

import (
	"context"
	"net"
	"testing"
	"time"
)

func TestRemoveUDPPeerKeepsReplacement(t *testing.T) {
	old := &udpPeer{}
	replacement := &udpPeer{}
	peers := map[string]*udpPeer{"client": replacement}
	if removeUDPPeer(peers, "client", old) || peers["client"] != replacement {
		t.Fatal("late reader removed the replacement peer")
	}
	if !removeUDPPeer(peers, "client", replacement) || len(peers) != 0 {
		t.Fatal("current peer was not removed")
	}
}

func TestUDPForwardRoundTripAndShutdown(t *testing.T) {
	upstream, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer upstream.Close()
	go func() {
		buf := make([]byte, 256)
		for {
			n, addr, err := upstream.ReadFrom(buf)
			if err != nil {
				return
			}
			_, _ = upstream.WriteTo(buf[:n], addr)
		}
	}()
	local, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer local.Close()
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	done := make(chan struct{})
	go func() {
		defer close(done)
		serveUDPForward(ctx, local, func(ctx context.Context) (net.Conn, error) {
			var dialer net.Dialer
			return dialer.DialContext(ctx, "udp", upstream.LocalAddr().String())
		})
	}()
	client, err := net.Dial("udp", local.LocalAddr().String())
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close()
	if err := client.SetDeadline(time.Now().Add(3 * time.Second)); err != nil {
		t.Fatal(err)
	}
	for _, payload := range []string{"first", "second"} {
		if _, err := client.Write([]byte(payload)); err != nil {
			t.Fatal(err)
		}
		buf := make([]byte, 256)
		n, err := client.Read(buf)
		if err != nil || string(buf[:n]) != payload {
			t.Fatalf("echo = %q, err = %v", buf[:n], err)
		}
	}
	cancel()
	_ = local.Close()
	select {
	case <-done:
	case <-time.After(3 * time.Second):
		t.Fatal("UDP relay did not stop")
	}
}

func TestClientPortOffsetCoexistsWithHost(t *testing.T) {
	hostTCP, hostUDP, err := bindClientPorts(0)
	if err != nil {
		t.Logf("default host ports already in use: %v", err)
	}
	defer func() {
		for _, ln := range hostTCP {
			_ = ln.Close()
		}
		for _, pc := range hostUDP {
			_ = pc.Close()
		}
	}()
	offset := 15000
	for _, candidate := range []int{15000, 15500, 16000, 16500, 17000} {
		offset = candidate
		tcp, udp, err := bindClientPorts(offset)
		if err == nil {
			testClientPortReservation(t, tcp, udp, offset)
			return
		}
	}
	t.Fatalf("no free test ports near offset %d", offset)
}

func testClientPortReservation(t *testing.T, tcp map[int]net.Listener, udp map[int]net.PacketConn, offset int) {
	defer func() {
		for _, ln := range tcp {
			_ = ln.Close()
		}
		for _, pc := range udp {
			_ = pc.Close()
		}
	}()
	if len(tcp) != len(streamTCPPorts) || len(udp) != len(streamUDPPorts) {
		t.Fatal("incomplete client port reservation")
	}
	if tcp[47989].Addr().(*net.TCPAddr).Port != 47989+offset {
		t.Fatal("incorrect TCP port mapping")
	}
	if udp[47998].LocalAddr().(*net.UDPAddr).Port != 47998+offset {
		t.Fatal("incorrect UDP port mapping")
	}
	if _, _, err := bindClientPorts(offset); err == nil {
		t.Fatal("duplicate allocation unexpectedly succeeded")
	}
}

func TestFerryPortsAreSeparateAndPlatformSpecific(t *testing.T) {
	for _, test := range []struct {
		os       string
		tcp, udp []int
	}{
		{"darwin", []int{5900}, []int{5900, 5901, 5902, 5903, 5904, 5905, 5906, 5907, 5908, 5909}},
		{"windows", []int{3389}, []int{3389}},
		{"linux", nil, nil},
	} {
		tcp, udp := ferryPorts(test.os)
		if len(tcp) != len(test.tcp) || len(udp) != len(test.udp) {
			t.Fatalf("%s unexpected ports: %v %v", test.os, tcp, udp)
		}
		for i, p := range test.tcp {
			if tcp[i] != p {
				t.Fatalf("%s TCP: %v", test.os, tcp)
			}
		}
		for i, p := range test.udp {
			if udp[i] != p {
				t.Fatalf("%s UDP: %v", test.os, udp)
			}
		}
		for _, p := range append(tcp, udp...) {
			for _, base := range append(append([]int{}, streamTCPPorts...), streamUDPPorts...) {
				if p == base {
					t.Fatalf("Ferry port %d overlaps Moonlight group", p)
				}
			}
		}
	}
}

func TestFerryBridgeRequiresHostMode(t *testing.T) {
	d := newDaemon(t.TempDir(), "qa", "test")
	if _, err := d.setFerryBridgeInner(true); err == nil {
		t.Fatal("enabled Ferry bridge without Host Mode")
	}
	if _, err := d.setFerryBridgeInner(false); err != nil {
		t.Fatal(err)
	}
	if d.ferryBridge != nil {
		t.Fatal("disabled bridge not cleared")
	}
}
