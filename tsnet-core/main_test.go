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
