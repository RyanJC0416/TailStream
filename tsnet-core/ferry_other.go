//go:build !darwin

package main

import (
	"context"
	"fmt"
	"net/netip"

	"tailscale.com/tsnet"
)

func startDarwinFerryBridge(_ context.Context, _ *tsnet.Server, _ netip.Addr, _ *hostBridgeSession, _ []int) error {
	return fmt.Errorf("native macOS media relay is not available on this OS")
}
