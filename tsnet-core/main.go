package main

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/netip"
	"os"
	"os/signal"
	"path/filepath"
	"runtime"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"

	"tailscale.com/client/local"
	"tailscale.com/ipn"
	"tailscale.com/tailcfg"
	"tailscale.com/tsnet"
)

var (
	streamTCPPorts = []int{47984, 47989, 47990, 48010}
	streamUDPPorts = []int{47998, 47999, 48000, 48002, 48010}
)

type PeerDTO struct {
	ID       string `json:"id"`
	HostName string `json:"hostName"`
	DNSName  string `json:"dnsName"`
	OS       string `json:"os"`
	IP       string `json:"ip"`
	Online   bool   `json:"online"`
	Active   bool   `json:"active"`
	CurAddr  string `json:"curAddr"`
	Relay    string `json:"relay"`
}

type StatusDTO struct {
	SidecarAvailable   bool      `json:"sidecarAvailable"`
	Started            bool      `json:"started"`
	BackendState       string    `json:"backendState"`
	AuthURL            string    `json:"authUrl"`
	SelfIP             string    `json:"selfIp"`
	HostName           string    `json:"hostName"`
	DNSName            string    `json:"dnsName"`
	Online             bool      `json:"online"`
	Peers              []PeerDTO `json:"peers"`
	TunnelTarget       string    `json:"tunnelTarget"`
	TunnelReady        bool      `json:"tunnelReady"`
	TunnelErrors       []string  `json:"tunnelErrors"`
	HostBridgeEnabled  bool      `json:"hostBridgeEnabled"`
	HostBridgeErrors   []string  `json:"hostBridgeErrors"`
	FerryBridgeEnabled bool      `json:"ferryBridgeEnabled"`
	FerryBridgeError   string    `json:"ferryBridgeError"`
}

type PingHopDTO struct {
	Line      string   `json:"line"`
	Mode      string   `json:"mode"`
	Via       string   `json:"via"`
	LatencyMs *float64 `json:"latencyMs"`
}

type PingResultDTO struct {
	Target       string       `json:"target"`
	Ok           bool         `json:"ok"`
	IsDirect     bool         `json:"isDirect"`
	Summary      string       `json:"summary"`
	AvgLatencyMs *float64     `json:"avgLatencyMs"`
	Hops         []PingHopDTO `json:"hops"`
	RawOutput    string       `json:"rawOutput"`
}

type tunnelSession struct {
	targetIP   string
	portOffset int
	cancel     context.CancelFunc
	closers    []io.Closer
	errors     []string
}

type hostBridgeSession struct {
	cancel  context.CancelFunc
	closers []io.Closer
	errors  []string
}

type Daemon struct {
	mu               sync.Mutex
	bridgeMu         sync.Mutex
	stateDir         string
	hostname         string
	srv              *tsnet.Server
	lc               *local.Client
	started          bool
	authURL          string
	tunnel           *tunnelSession
	hostBridge       *hostBridgeSession
	ferryBridge      *hostBridgeSession
	ferryBridgeError string
	authToken        string
}

func newDaemon(stateDir, hostname, token string) *Daemon {
	return &Daemon{
		stateDir:  stateDir,
		hostname:  sanitizeHostname(hostname),
		authToken: token,
	}
}

func sanitizeHostname(raw string) string {
	var b strings.Builder
	for _, r := range strings.ToLower(strings.TrimSpace(raw)) {
		if (r >= 'a' && r <= 'z') || (r >= '0' && r <= '9') || r == '-' {
			b.WriteRune(r)
		} else if r == ' ' || r == '_' || r == '.' {
			b.WriteRune('-')
		}
	}
	res := strings.Trim(b.String(), "-")
	if res == "" {
		return "tailstream-node"
	}
	if len(res) > 48 {
		res = res[:48]
	}
	return res
}

func (d *Daemon) startServer(authKey, customHostname string) error {
	d.mu.Lock()
	if customHostname != "" {
		d.hostname = sanitizeHostname(customHostname)
	}
	// If already started and no new authKey passed, reuse running server.
	if d.started && d.srv != nil && authKey == "" {
		d.mu.Unlock()
		return nil
	}
	if d.srv != nil {
		d.closeTunnelLocked()
		d.closeHostBridgeLocked()
		_ = d.srv.Close()
		d.srv = nil
		d.lc = nil
		d.started = false
	}

	_ = os.MkdirAll(d.stateDir, 0o700)
	srv := &tsnet.Server{
		Dir:      d.stateDir,
		Hostname: d.hostname,
		AuthKey:  strings.TrimSpace(authKey),
		Logf:     func(string, ...any) {},
		UserLogf: func(format string, args ...any) {
			msg := fmt.Sprintf(format, args...)
			if idx := strings.Index(msg, "https://login.tailscale.com/"); idx >= 0 {
				url := strings.Fields(msg[idx:])[0]
				d.mu.Lock()
				d.authURL = url
				d.mu.Unlock()
			}
		},
	}
	if err := srv.Start(); err != nil {
		d.mu.Unlock()
		return fmt.Errorf("tsnet start failed: %w", err)
	}
	lc, err := srv.LocalClient()
	if err != nil {
		_ = srv.Close()
		d.mu.Unlock()
		return fmt.Errorf("tsnet LocalClient failed: %w", err)
	}
	d.srv = srv
	d.lc = lc
	d.started = true
	d.authURL = ""
	d.mu.Unlock()

	// Watch IPN bus for BrowseToURL / Running transitions and trigger interactive login ONCE.
	go func(hasAuthKey bool) {
		ctx, cancel := context.WithCancel(context.Background())
		defer cancel()

		watcher, err := lc.WatchIPNBus(ctx, ipn.NotifyInitialState)
		if err != nil {
			return
		}
		defer watcher.Close()

		loginTriggered := false
		for {
			n, err := watcher.Next()
			if err != nil {
				return
			}
			if n.BrowseToURL != nil && *n.BrowseToURL != "" {
				d.mu.Lock()
				d.authURL = *n.BrowseToURL
				d.mu.Unlock()
			}
			if n.State != nil {
				if *n.State == ipn.Running {
					d.mu.Lock()
					d.authURL = ""
					d.mu.Unlock()
					go d.restoreHostBridge(lc)
				} else if *n.State == ipn.NeedsLogin && !hasAuthKey && !loginTriggered {
					loginTriggered = true
					go func() {
						lctx, lcancel := context.WithTimeout(context.Background(), 20*time.Second)
						defer lcancel()
						_ = lc.StartLoginInteractive(lctx)
					}()
				}
			}
		}
	}(strings.TrimSpace(authKey) != "")

	return nil
}

func (d *Daemon) getStatus(ctx context.Context) StatusDTO {
	d.mu.Lock()
	srv := d.srv
	lc := d.lc
	started := d.started
	cachedAuthURL := d.authURL
	var tunnelTarget string
	var tunnelReady bool
	tunnelErrors := []string{}
	if d.tunnel != nil {
		tunnelTarget = d.tunnel.targetIP
		tunnelReady = len(d.tunnel.closers) > 0
		tunnelErrors = append(tunnelErrors, d.tunnel.errors...)
	}
	var hostBridgeEnabled bool
	hostBridgeErrors := []string{}
	if d.hostBridge != nil {
		hostBridgeEnabled = len(d.hostBridge.closers) > 0
		hostBridgeErrors = append(hostBridgeErrors, d.hostBridge.errors...)
	}
	ferryBridgeEnabled := d.ferryBridge != nil && len(d.ferryBridge.closers) > 0
	ferryBridgeError := d.ferryBridgeError
	d.mu.Unlock()

	dto := StatusDTO{
		SidecarAvailable:   true,
		Started:            started,
		BackendState:       "Stopped",
		AuthURL:            cachedAuthURL,
		HostName:           d.hostname,
		Peers:              []PeerDTO{},
		TunnelTarget:       tunnelTarget,
		TunnelReady:        tunnelReady,
		TunnelErrors:       tunnelErrors,
		HostBridgeEnabled:  hostBridgeEnabled,
		HostBridgeErrors:   hostBridgeErrors,
		FerryBridgeEnabled: ferryBridgeEnabled,
		FerryBridgeError:   ferryBridgeError,
	}

	if !started || srv == nil || lc == nil {
		return dto
	}

	st, err := lc.Status(ctx)
	if err != nil || st == nil {
		dto.BackendState = "Starting"
		return dto
	}

	dto.BackendState = st.BackendState
	if st.AuthURL != "" {
		dto.AuthURL = st.AuthURL
	}
	if st.Self != nil {
		dto.HostName = st.Self.HostName
		dto.DNSName = strings.TrimSuffix(st.Self.DNSName, ".")
		dto.Online = st.Self.Online
		for _, ip := range st.Self.TailscaleIPs {
			if ip.Is4() {
				dto.SelfIP = ip.String()
				break
			}
		}
	}

	peers := make([]PeerDTO, 0, len(st.Peer))
	for _, p := range st.Peer {
		var ip4 string
		for _, ip := range p.TailscaleIPs {
			if ip.Is4() {
				ip4 = ip.String()
				break
			}
		}
		if ip4 == "" {
			continue
		}
		peers = append(peers, PeerDTO{
			ID:       string(p.ID),
			HostName: p.HostName,
			DNSName:  strings.TrimSuffix(p.DNSName, "."),
			OS:       p.OS,
			IP:       ip4,
			Online:   p.Online,
			Active:   p.Active,
			CurAddr:  p.CurAddr,
			Relay:    p.Relay,
		})
	}
	sort.Slice(peers, func(i, j int) bool {
		if peers[i].Online != peers[j].Online {
			return peers[i].Online
		}
		return strings.ToLower(peers[i].HostName) < strings.ToLower(peers[j].HostName)
	})
	dto.Peers = peers
	return dto
}

func (d *Daemon) pingPeer(ctx context.Context, targetIP string, count int) PingResultDTO {
	if count < 1 {
		count = 3
	}
	if count > 8 {
		count = 8
	}
	d.mu.Lock()
	lc := d.lc
	d.mu.Unlock()
	if lc == nil {
		return PingResultDTO{
			Target:    targetIP,
			Ok:        false,
			Summary:   "Built-in Tailscale is not running",
			Hops:      []PingHopDTO{},
			RawOutput: "Built-in Tailscale is not running",
		}
	}
	addr, err := netip.ParseAddr(strings.TrimSpace(targetIP))
	if err != nil {
		return PingResultDTO{
			Target:    targetIP,
			Ok:        false,
			Summary:   "Invalid IP address: " + err.Error(),
			Hops:      []PingHopDTO{},
			RawOutput: err.Error(),
		}
	}

	hops := make([]PingHopDTO, 0, count)
	rawLines := make([]string, 0, count)
	var latSum float64
	var latCnt int
	directSeen := false

	for i := 0; i < count; i++ {
		pctx, cancel := context.WithTimeout(ctx, 5*time.Second)
		res, err := lc.Ping(pctx, addr, tailcfg.PingDisco)
		cancel()
		if err != nil {
			line := fmt.Sprintf("ping %s error: %v", targetIP, err)
			rawLines = append(rawLines, line)
			hops = append(hops, PingHopDTO{Line: line, Mode: "error"})
			continue
		}
		if res.Err != "" {
			line := fmt.Sprintf("ping %s error: %s", targetIP, res.Err)
			rawLines = append(rawLines, line)
			hops = append(hops, PingHopDTO{Line: line, Mode: "error"})
			continue
		}
		ms := res.LatencySeconds * 1000.0
		msVal := ms
		latSum += ms
		latCnt++
		mode := "derp"
		via := fmt.Sprintf("DERP(%s)", res.DERPRegionCode)
		if res.Endpoint != "" {
			mode = "direct"
			via = res.Endpoint
			directSeen = true
		}
		line := fmt.Sprintf("pong from %s (%s) via %s in %.1fms", res.NodeName, res.NodeIP, via, ms)
		rawLines = append(rawLines, line)
		hops = append(hops, PingHopDTO{
			Line:      line,
			Mode:      mode,
			Via:       via,
			LatencyMs: &msVal,
		})
	}

	ok := latCnt > 0
	var avg *float64
	if latCnt > 0 {
		v := latSum / float64(latCnt)
		avg = &v
	}
	summary := "Unreachable"
	if directSeen && avg != nil {
		summary = fmt.Sprintf("Direct P2P (%.1f ms)", *avg)
	} else if ok && avg != nil {
		summary = fmt.Sprintf("Relayed via DERP (%.1f ms)", *avg)
	}

	return PingResultDTO{
		Target:       targetIP,
		Ok:           ok,
		IsDirect:     directSeen,
		Summary:      summary,
		AvgLatencyMs: avg,
		Hops:         hops,
		RawOutput:    strings.Join(rawLines, "\n"),
	}
}

func (d *Daemon) closeTunnelLocked() {
	if d.tunnel == nil {
		return
	}
	d.tunnel.cancel()
	for _, c := range d.tunnel.closers {
		_ = c.Close()
	}
	d.tunnel = nil
}

func (d *Daemon) openClientTunnel(targetIP string) (map[string]any, error) {
	targetIP = strings.TrimSpace(targetIP)
	if targetIP == "" {
		return nil, fmt.Errorf("targetIp is required")
	}

	d.mu.Lock()
	srv := d.srv
	if srv == nil || !d.started {
		d.mu.Unlock()
		return nil, fmt.Errorf("built-in tsnet is not running")
	}
	if d.tunnel != nil && d.tunnel.targetIP == targetIP && len(d.tunnel.closers) > 0 {
		errs := make([]string, 0, len(d.tunnel.errors))
		errs = append(errs, d.tunnel.errors...)
		offset := d.tunnel.portOffset
		d.mu.Unlock()
		return map[string]any{
			"ok":         true,
			"localIp":    "127.0.0.1",
			"portOffset": offset,
			"targetIp":   targetIP,
			"errors":     errs,
		}, nil
	}
	d.closeTunnelLocked()

	// Never compete with the local host engine for its default GameStream ports.
	// All ports are reserved as a group before forwarding starts.
	var sess *tunnelSession
	var errs []string
	for _, offset := range []int{10000, 11000, 12000, 13000, 14000} {
		ctx, cancel := context.WithCancel(context.Background())
		candidate := &tunnelSession{targetIP: targetIP, portOffset: offset, cancel: cancel}
		tcp, udp, err := bindClientPorts(offset)
		if err != nil {
			cancel()
			errs = append(errs, err.Error())
			continue
		}
		for port, ln := range tcp {
			candidate.closers = append(candidate.closers, ln)
			p := port
			go serveTCPForward(ctx, ln, func(cctx context.Context) (net.Conn, error) {
				return srv.Dial(cctx, "tcp", fmt.Sprintf("%s:%d", targetIP, p))
			})
		}
		for port, pc := range udp {
			if uc, ok := pc.(*net.UDPConn); ok {
				_ = uc.SetReadBuffer(4 * 1024 * 1024)
				_ = uc.SetWriteBuffer(4 * 1024 * 1024)
			}
			candidate.closers = append(candidate.closers, pc)
			p := port
			go serveUDPForward(ctx, pc, func(cctx context.Context) (net.Conn, error) {
				return srv.Dial(cctx, "udp", fmt.Sprintf("%s:%d", targetIP, p))
			})
		}
		sess = candidate
		break
	}
	if sess == nil {
		d.mu.Unlock()
		return nil, fmt.Errorf("local_port_busy: %s", strings.Join(errs, "; "))
	}
	d.tunnel = sess
	errs = append([]string{}, sess.errors...)
	d.mu.Unlock()

	return map[string]any{
		"ok":         len(sess.closers) > 0,
		"localIp":    "127.0.0.1",
		"portOffset": sess.portOffset,
		"targetIp":   targetIP,
		"errors":     errs,
	}, nil
}

// Reserve every required TCP and UDP port or release the partial reservation.
func bindClientPorts(offset int) (map[int]net.Listener, map[int]net.PacketConn, error) {
	tcp := make(map[int]net.Listener)
	udp := make(map[int]net.PacketConn)
	cleanup := func() {
		for _, ln := range tcp {
			_ = ln.Close()
		}
		for _, pc := range udp {
			_ = pc.Close()
		}
	}
	for _, port := range streamTCPPorts {
		ln, err := net.Listen("tcp4", fmt.Sprintf("127.0.0.1:%d", port+offset))
		if err != nil {
			cleanup()
			return nil, nil, err
		}
		tcp[port] = ln
	}
	for _, port := range streamUDPPorts {
		pc, err := net.ListenPacket("udp4", fmt.Sprintf("127.0.0.1:%d", port+offset))
		if err != nil {
			cleanup()
			return nil, nil, err
		}
		udp[port] = pc
	}
	return tcp, udp, nil
}

func (d *Daemon) closeFerryBridgeLocked() {
	d.ferryBridgeError = ""
	if d.ferryBridge == nil {
		return
	}
	d.ferryBridge.cancel()
	for _, c := range d.ferryBridge.closers {
		_ = c.Close()
	}
	d.ferryBridge = nil
}

func (d *Daemon) closeHostBridgeLocked() {
	d.closeFerryBridgeLocked()
	if d.hostBridge == nil {
		return
	}
	d.hostBridge.cancel()
	for _, c := range d.hostBridge.closers {
		_ = c.Close()
	}
	d.hostBridge = nil
}

func (d *Daemon) hostBridgePreferencePath() string {
	return filepath.Join(d.stateDir, "host-bridge.enabled")
}

func (d *Daemon) ferryBridgePreferencePath() string {
	return filepath.Join(d.stateDir, "ferry-bridge.enabled")
}

func (d *Daemon) restoreHostBridge(lc *local.Client) {
	d.bridgeMu.Lock()
	defer d.bridgeMu.Unlock()
	d.mu.Lock()
	current := lc == d.lc && d.started
	d.mu.Unlock()
	if !current {
		return
	}
	if _, err := os.Stat(d.hostBridgePreferencePath()); err == nil {
		if _, err := d.setHostBridgeInner(true); err == nil {
			d.refreshFerryBridge()
		}
	}
}

func (d *Daemon) setHostBridge(enabled bool) (map[string]any, error) {
	d.bridgeMu.Lock()
	defer d.bridgeMu.Unlock()
	if !enabled {
		// Disabling Host Mode also disables the optional native-protocol bridge.
		if err := os.Remove(d.ferryBridgePreferencePath()); err != nil && !os.IsNotExist(err) {
			_, _ = d.setHostBridgeInner(false)
			return nil, fmt.Errorf("could not persist Ferry bridge disabled: %w", err)
		}
		// Remove the preference before closing so restart cannot re-enable it.
		if err := os.Remove(d.hostBridgePreferencePath()); err != nil && !os.IsNotExist(err) {
			_, _ = d.setHostBridgeInner(false)
			return nil, fmt.Errorf("could not persist host bridge disabled: %w", err)
		}
	}
	result, err := d.setHostBridgeInner(enabled)
	if err == nil && enabled {
		if err = os.WriteFile(d.hostBridgePreferencePath(), []byte("enabled\n"), 0o600); err != nil {
			_, _ = d.setHostBridgeInner(false)
			return nil, fmt.Errorf("could not persist host bridge enabled: %w", err)
		}
		// One Host Mode switch covers both streaming and existing native OS
		// remote desktop services. An unavailable native service must not
		// prevent the Moonlight host from working.
		d.refreshFerryBridge()
	}
	return result, err
}

func (d *Daemon) setHostBridgeInner(enabled bool) (map[string]any, error) {
	d.mu.Lock()
	srv := d.srv
	lc := d.lc
	if !enabled {
		d.closeHostBridgeLocked()
		d.mu.Unlock()
		return map[string]any{"ok": true, "enabled": false}, nil
	}
	if srv == nil || lc == nil || !d.started {
		d.mu.Unlock()
		return nil, fmt.Errorf("built-in tsnet is not running")
	}
	if d.hostBridge != nil && len(d.hostBridge.closers) > 0 {
		errs := make([]string, 0, len(d.hostBridge.errors))
		errs = append(errs, d.hostBridge.errors...)
		d.mu.Unlock()
		return map[string]any{"ok": true, "enabled": true, "errors": errs}, nil
	}
	d.closeHostBridgeLocked()
	d.mu.Unlock()

	ip4, _ := srv.TailscaleIPs()
	if !ip4.IsValid() {
		return nil, fmt.Errorf("built-in tsnet has no Tailscale IPv4 yet (please sign in first)")
	}

	ctx, cancel := context.WithCancel(context.Background())
	hb := &hostBridgeSession{cancel: cancel}

	// Listen on tsnet TCP ports and forward to local Apollo/Sunshine on 127.0.0.1
	for _, port := range streamTCPPorts {
		ln, err := srv.Listen("tcp", fmt.Sprintf(":%d", port))
		if err != nil {
			hb.errors = append(hb.errors, fmt.Sprintf("tsnet TCP %d: %v", port, err))
			continue
		}
		hb.closers = append(hb.closers, ln)
		p := port
		go serveTCPForward(ctx, ln, func(cctx context.Context) (net.Conn, error) {
			var dialer net.Dialer
			return dialer.DialContext(cctx, "tcp", fmt.Sprintf("127.0.0.1:%d", p))
		})
	}

	// Listen on tsnet UDP ports and forward to local Apollo/Sunshine on 127.0.0.1
	for _, port := range streamUDPPorts {
		pc, err := srv.ListenPacket("udp4", net.JoinHostPort(ip4.String(), fmt.Sprintf("%d", port)))
		if err != nil {
			hb.errors = append(hb.errors, fmt.Sprintf("tsnet UDP %d: %v", port, err))
			continue
		}
		hb.closers = append(hb.closers, pc)
		p := port
		go serveUDPForward(ctx, pc, func(cctx context.Context) (net.Conn, error) {
			var dialer net.Dialer
			return dialer.DialContext(cctx, "udp4", fmt.Sprintf("127.0.0.1:%d", p))
		})
	}

	d.mu.Lock()
	if len(hb.errors) != 0 || d.srv != srv || !d.started {
		cancel()
		for _, c := range hb.closers {
			_ = c.Close()
		}
		d.mu.Unlock()
		return nil, fmt.Errorf("host bridge unavailable: %s", strings.Join(hb.errors, "; "))
	}
	d.hostBridge = hb
	errs := make([]string, 0, len(hb.errors))
	errs = append(errs, hb.errors...)
	d.mu.Unlock()

	return map[string]any{
		"ok":      len(hb.closers) > 0,
		"enabled": true,
		"selfIp":  ip4.String(),
		"errors":  errs,
	}, nil
}

// Native OS protocols supported by Ferry. These are host-only and must never
// be added to the Moonlight client tunnel's local offset port group.
func ferryPorts(goos string) (tcp, udp []int) {
	switch goos {
	case "darwin":
		// Ferry diagnostic explicitly requires native UDP pass-through for 5900–5909.
		// TCP control stays on 5900; do not expose unrelated TCP services.
		return []int{5900}, []int{5900, 5901, 5902, 5903, 5904, 5905, 5906, 5907, 5908, 5909}
	case "windows":
		return []int{3389}, []int{3389}
	default:
		return nil, nil
	}
}

// Called with bridgeMu held; preserve primary host bridge on a native
// service failure and surface a status diagnostic instead.
func (d *Daemon) refreshFerryBridge() {
	_, err := d.setFerryBridgeInner(true)
	d.mu.Lock()
	defer d.mu.Unlock()
	d.ferryBridgeError = ""
	if err != nil {
		d.ferryBridgeError = err.Error()
	}
}

// The existing OS listener must already be enabled by the user. No system
// settings, firewall rules, credentials, or authentication are changed.
// Only the private tsnet node's IPv4 address is bound, not a public interface.
func (d *Daemon) setFerryBridgeInner(enabled bool) (map[string]any, error) {
	d.mu.Lock()
	srv := d.srv
	if !enabled {
		d.closeFerryBridgeLocked()
		d.mu.Unlock()
		return map[string]any{"ok": true, "enabled": false}, nil
	}
	if srv == nil || !d.started || d.hostBridge == nil {
		d.mu.Unlock()
		return nil, fmt.Errorf("enable Host Mode first")
	}
	if d.ferryBridge != nil {
		d.mu.Unlock()
		return map[string]any{"ok": true, "enabled": true}, nil
	}
	d.mu.Unlock()
	tcpPorts, udpPorts := ferryPorts(runtime.GOOS)
	if len(tcpPorts) == 0 {
		return nil, fmt.Errorf("native remote desktop bridge is not supported on this OS")
	}
	ip4, _ := srv.TailscaleIPs()
	if !ip4.IsValid() {
		return nil, fmt.Errorf("built-in tsnet has no IPv4")
	}
	// Fail closed if the local authenticated OS service is not listening.
	for _, port := range tcpPorts {
		c, err := net.DialTimeout("tcp4", fmt.Sprintf("127.0.0.1:%d", port), 2*time.Second)
		if err != nil {
			return nil, fmt.Errorf("native remote desktop service is not listening on port %d: %w", port, err)
		}
		_ = c.Close()
	}
	ctx, cancel := context.WithCancel(context.Background())
	hb := &hostBridgeSession{cancel: cancel}
	fail := func(err error) (map[string]any, error) {
		cancel()
		for _, c := range hb.closers {
			_ = c.Close()
		}
		return nil, err
	}
	if runtime.GOOS == "darwin" {
		if err := startDarwinFerryBridge(ctx, srv, ip4, hb, udpPorts); err != nil {
			return fail(err)
		}
	} else {
		for _, port := range tcpPorts {
			p := port
			ln, err := srv.Listen("tcp4", net.JoinHostPort(ip4.String(), fmt.Sprint(p)))
			if err != nil {
				return fail(fmt.Errorf("native TCP %d: %w", p, err))
			}
			hb.closers = append(hb.closers, ln)
			go serveTCPForward(ctx, ln, func(cctx context.Context) (net.Conn, error) {
				return (&net.Dialer{}).DialContext(cctx, "tcp4", fmt.Sprintf("127.0.0.1:%d", p))
			})
		}
		for _, port := range udpPorts {
			p := port
			pc, err := srv.ListenPacket("udp4", net.JoinHostPort(ip4.String(), fmt.Sprint(p)))
			if err != nil {
				return fail(fmt.Errorf("native UDP %d: %w", p, err))
			}
			hb.closers = append(hb.closers, pc)
			go serveUDPForward(ctx, pc, func(cctx context.Context) (net.Conn, error) {
				return (&net.Dialer{}).DialContext(cctx, "udp4", fmt.Sprintf("127.0.0.1:%d", p))
			})
		}
	}
	d.mu.Lock()
	defer d.mu.Unlock()
	if d.srv != srv || !d.started || d.hostBridge == nil {
		return fail(fmt.Errorf("host mode changed while enabling native bridge"))
	}
	d.ferryBridge = hb
	return map[string]any{"ok": true, "enabled": true, "tcpPorts": tcpPorts, "udpPorts": udpPorts}, nil
}

func serveTCPForward(ctx context.Context, ln net.Listener, dialUpstream func(context.Context) (net.Conn, error)) {
	for {
		clientConn, err := ln.Accept()
		if err != nil {
			return
		}
		go func(c net.Conn) {
			defer c.Close()
			dctx, cancel := context.WithTimeout(ctx, 10*time.Second)
			up, err := dialUpstream(dctx)
			cancel()
			if err != nil {
				return
			}
			defer up.Close()
			done := make(chan struct{}, 2)
			go func() {
				_, _ = io.Copy(up, c)
				done <- struct{}{}
			}()
			go func() {
				_, _ = io.Copy(c, up)
				done <- struct{}{}
			}()
			select {
			case <-done:
			case <-ctx.Done():
			}
		}(clientConn)
	}
}

type udpPeer struct {
	upstream    net.Conn
	lastSeenSec atomic.Int64
}

// Caller must hold the peer-map lock. An old reader must never erase a newer
// connection that reused the same local address.
func removeUDPPeer(peers map[string]*udpPeer, key string, expected *udpPeer) bool {
	if peers[key] != expected {
		return false
	}
	delete(peers, key)
	return true
}

func serveUDPForward(ctx context.Context, pc net.PacketConn, dialUpstream func(context.Context) (net.Conn, error)) {
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	var mu sync.RWMutex
	peers := make(map[string]*udpPeer)

	go func() {
		ticker := time.NewTicker(20 * time.Second)
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				mu.Lock()
				for k, p := range peers {
					_ = p.upstream.Close()
					delete(peers, k)
				}
				mu.Unlock()
				return
			case <-ticker.C:
				cutoff := time.Now().Add(-60 * time.Second).Unix()
				mu.Lock()
				for k, p := range peers {
					if p.lastSeenSec.Load() < cutoff {
						_ = p.upstream.Close()
						delete(peers, k)
					}
				}
				mu.Unlock()
			}
		}
	}()

	buf := make([]byte, 65535)
	for {
		n, srcAddr, err := pc.ReadFrom(buf)
		if err != nil {
			return
		}
		key := srcAddr.String()
		nowSec := time.Now().Unix()

		mu.RLock()
		peer, exists := peers[key]
		mu.RUnlock()

		if !exists {
			dialCtx, dialCancel := context.WithTimeout(ctx, 3*time.Second)
			up, derr := dialUpstream(dialCtx)
			dialCancel()
			if derr != nil {
				continue
			}
			peer = &udpPeer{upstream: up}
			peer.lastSeenSec.Store(nowSec)
			mu.Lock()
			if ctx.Err() != nil {
				mu.Unlock()
				_ = up.Close()
				return
			}
			peers[key] = peer
			mu.Unlock()
			go func(addr net.Addr, conn net.Conn, k string, p *udpPeer) {
				rbuf := make([]byte, 65535)
				for {
					rn, rerr := conn.Read(rbuf)
					if rerr != nil {
						mu.Lock()
						removeUDPPeer(peers, k, p)
						mu.Unlock()
						_ = conn.Close()
						return
					}
					p.lastSeenSec.Store(time.Now().Unix())
					_, _ = pc.WriteTo(rbuf[:rn], addr)
				}
			}(srcAddr, up, key, peer)
		} else {
			peer.lastSeenSec.Store(nowSec)
		}

		if _, err := peer.upstream.Write(buf[:n]); err != nil {
			mu.Lock()
			removeUDPPeer(peers, key, peer)
			mu.Unlock()
			_ = peer.upstream.Close()
		}
	}
}

func randomToken() string {
	b := make([]byte, 16)
	_, _ = rand.Read(b)
	return hex.EncodeToString(b)
}

func writeJSON(w http.ResponseWriter, code int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(code)
	_ = json.NewEncoder(w).Encode(v)
}

func main() {
	stateDir := flag.String("state-dir", "", "tsnet state directory")
	hostname := flag.String("hostname", "", "tsnet node hostname")
	apiAddr := flag.String("api-addr", "127.0.0.1:0", "local control HTTP listen address")
	watchParent := flag.Bool("watch-parent-stdin", false, "exit when the owning app closes its stdin pipe")
	flag.Parse()

	dir := *stateDir
	if dir == "" {
		cfgDir, _ := os.UserConfigDir()
		dir = filepath.Join(cfgDir, "tailstream-tsnet")
	}
	host := *hostname
	if host == "" {
		h, _ := os.Hostname()
		host = "tailstream-" + h
	}

	token := randomToken()
	daemon := newDaemon(dir, host, token)

	ln, err := net.Listen("tcp", *apiAddr)
	if err != nil {
		log.Fatalf("listen %s failed: %v", *apiAddr, err)
	}

	mux := http.NewServeMux()
	auth := func(next http.HandlerFunc) http.HandlerFunc {
		return func(w http.ResponseWriter, r *http.Request) {
			if r.Header.Get("Authorization") != "Bearer "+daemon.authToken {
				writeJSON(w, http.StatusUnauthorized, map[string]string{"error": "unauthorized"})
				return
			}
			next(w, r)
		}
	}

	mux.HandleFunc("/status", auth(func(w http.ResponseWriter, r *http.Request) {
		ctx, cancel := context.WithTimeout(r.Context(), 5*time.Second)
		defer cancel()
		writeJSON(w, http.StatusOK, daemon.getStatus(ctx))
	}))

	mux.HandleFunc("/start", auth(func(w http.ResponseWriter, r *http.Request) {
		var body struct {
			AuthKey  string `json:"authKey"`
			Hostname string `json:"hostname"`
		}
		_ = json.NewDecoder(r.Body).Decode(&body)
		if err := daemon.startServer(body.AuthKey, body.Hostname); err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		time.Sleep(600 * time.Millisecond)
		ctx, cancel := context.WithTimeout(r.Context(), 5*time.Second)
		defer cancel()
		writeJSON(w, http.StatusOK, daemon.getStatus(ctx))
	}))

	mux.HandleFunc("/logout", auth(func(w http.ResponseWriter, r *http.Request) {
		daemon.bridgeMu.Lock()
		defer daemon.bridgeMu.Unlock()
		if err := os.Remove(daemon.ferryBridgePreferencePath()); err != nil && !os.IsNotExist(err) {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": "Unable to remove Ferry bridge preference"})
			return
		}
		if err := os.Remove(daemon.hostBridgePreferencePath()); err != nil && !os.IsNotExist(err) {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": "Unable to remove host bridge preference"})
			return
		}
		daemon.mu.Lock()
		lc := daemon.lc
		daemon.closeTunnelLocked()
		daemon.closeHostBridgeLocked()
		daemon.mu.Unlock()
		if lc != nil {
			ctx, cancel := context.WithTimeout(r.Context(), 8*time.Second)
			_ = lc.Logout(ctx)
			cancel()
		}
		writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
	}))

	mux.HandleFunc("/ping", auth(func(w http.ResponseWriter, r *http.Request) {
		var body struct {
			Target string `json:"target"`
			Count  int    `json:"count"`
		}
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid body"})
			return
		}
		res := daemon.pingPeer(r.Context(), body.Target, body.Count)
		writeJSON(w, http.StatusOK, res)
	}))

	mux.HandleFunc("/tunnel/open", auth(func(w http.ResponseWriter, r *http.Request) {
		var body struct {
			TargetIP string `json:"targetIp"`
		}
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid body"})
			return
		}
		res, err := daemon.openClientTunnel(body.TargetIP)
		if err != nil {
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
			return
		}
		writeJSON(w, http.StatusOK, res)
	}))

	mux.HandleFunc("/tunnel/close", auth(func(w http.ResponseWriter, r *http.Request) {
		daemon.mu.Lock()
		daemon.closeTunnelLocked()
		daemon.mu.Unlock()
		writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
	}))

	mux.HandleFunc("/host-bridge", auth(func(w http.ResponseWriter, r *http.Request) {
		var body struct {
			Enabled bool `json:"enabled"`
		}
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid body"})
			return
		}
		res, err := daemon.setHostBridge(body.Enabled)
		if err != nil {
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
			return
		}
		writeJSON(w, http.StatusOK, res)
	}))

	// Auto-start tsnet if existing state already exists in stateDir so returning users connect immediately.
	if _, err := os.Stat(filepath.Join(dir, "tailscaled.state")); err == nil {
		go func() { _ = daemon.startServer("", "") }()
	}

	srv := &http.Server{Handler: mux}
	go func() {
		_ = srv.Serve(ln)
	}()

	// Signal parent Tauri process with exact bound address and bearer token.
	fmt.Printf("READY %s %s\n", ln.Addr().String(), token)
	_ = os.Stdout.Sync()

	sigCh := make(chan os.Signal, 1)
	signal.Notify(sigCh, syscall.SIGINT, syscall.SIGTERM)
	parentDone := make(chan struct{})
	if *watchParent {
		go func() {
			_, _ = io.Copy(io.Discard, os.Stdin)
			close(parentDone)
		}()
	}
	select {
	case <-sigCh:
	case <-parentDone:
	}

	daemon.mu.Lock()
	daemon.closeTunnelLocked()
	daemon.closeHostBridgeLocked()
	if daemon.srv != nil {
		_ = daemon.srv.Close()
	}
	daemon.mu.Unlock()
	_ = srv.Close()
}
