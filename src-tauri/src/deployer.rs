use crate::models::{AppRole, DeployRequest, DeploySummary, HostEngine};
use crate::utils::{
    emit_log, emit_step, find_moonlight_bin, find_sunshine_bin, find_tailscale_bin,
    run_cmd_streaming,
};
#[cfg(target_os = "macos")]
use crate::utils::{find_brew_bin, run_cmd};
#[cfg(target_os = "windows")]
use crate::utils::{find_apollo_bin, find_in_path};
use tauri::AppHandle;

pub async fn run_deploy_pipeline(app: AppHandle, req: DeployRequest) -> DeploySummary {
    let mut completed = Vec::new();
    let mut warnings = Vec::new();
    let mut errors = Vec::new();

    let os = std::env::consts::OS;
    emit_log(
        &app,
        "info",
        format!(
            "=== TailStream One-Click Deploy started (OS: {}, Role: {:?}, Engine: {:?}) ===",
            os, req.role, req.host_engine
        ),
    );

    // STEP 1: Tailscale install & start
    if req.install_tailscale {
        emit_step(&app, "tailscale", "running", "Checking / installing official Tailscale...");
        match ensure_tailscale(&app, req.start_tailscale).await {
            Ok(msg) => {
                emit_step(&app, "tailscale", "done", &msg);
                completed.push(format!("tailscale: {}", msg));
            }
            Err(e) => {
                emit_step(&app, "tailscale", "error", &e);
                errors.push(format!("tailscale: {}", e));
            }
        }
    } else if req.start_tailscale {
        emit_step(&app, "tailscale", "running", "Starting official Tailscale...");
        match start_tailscale_only(&app).await {
            Ok(msg) => {
                emit_step(&app, "tailscale", "done", &msg);
                completed.push(format!("tailscale_start: {}", msg));
            }
            Err(e) => {
                emit_step(&app, "tailscale", "warn", &e);
                warnings.push(format!("tailscale_start: {}", e));
            }
        }
    }

    // STEP 2: Moonlight Client
    let wants_client = matches!(req.role, AppRole::Client | AppRole::Dual);
    if wants_client && req.install_moonlight {
        emit_step(&app, "moonlight", "running", "Checking / installing Moonlight client...");
        match ensure_moonlight(&app).await {
            Ok(msg) => {
                emit_step(&app, "moonlight", "done", &msg);
                completed.push(format!("moonlight: {}", msg));
            }
            Err(e) => {
                emit_step(&app, "moonlight", "error", &e);
                errors.push(format!("moonlight: {}", e));
            }
        }
    }

    // STEP 3: Host (Apollo or Sunshine)
    let wants_host = matches!(req.role, AppRole::Host | AppRole::Dual);
    if wants_host && req.install_host {
        emit_step(&app, "host", "running", "Deploying streaming host...");
        match ensure_host(&app, &req, &mut warnings).await {
            Ok(msg) => {
                emit_step(&app, "host", "done", &msg);
                completed.push(format!("host: {}", msg));
            }
            Err(e) => {
                emit_step(&app, "host", "error", &e);
                errors.push(format!("host: {}", e));
            }
        }
    }

    // STEP 4: Windows Host System Tuning (Firewall + AC Sleep)
    #[cfg(target_os = "windows")]
    {
        if wants_host && req.configure_firewall {
            emit_step(&app, "firewall", "running", "Configuring Windows Firewall rules...");
            match configure_windows_firewall(&app).await {
                Ok(msg) => {
                    emit_step(&app, "firewall", "done", &msg);
                    completed.push(format!("firewall: {}", msg));
                }
                Err(e) => {
                    emit_step(&app, "firewall", "warn", &e);
                    warnings.push(format!("firewall: {}", e));
                }
            }
        }
        if wants_host && req.disable_ac_sleep {
            emit_step(&app, "power", "running", "Disabling AC sleep / hibernate...");
            match disable_windows_ac_sleep(&app).await {
                Ok(msg) => {
                    emit_step(&app, "power", "done", &msg);
                    completed.push(format!("power: {}", msg));
                }
                Err(e) => {
                    emit_step(&app, "power", "warn", &e);
                    warnings.push(format!("power: {}", e));
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if wants_host && (req.configure_firewall || req.disable_ac_sleep) {
            emit_step(
                &app,
                "mac_tune",
                "done",
                "macOS Host tip: grant Screen Recording & Accessibility to Sunshine; use BetterDisplay or HDMI dummy plug for clamshell streaming.",
            );
            warnings.push(
                "macOS Host requires manual approval of Screen Recording & Accessibility permissions in System Settings."
                    .to_string(),
            );
        }
    }

    let ok = errors.is_empty();
    emit_log(
        &app,
        if ok { "success" } else { "error" },
        format!(
            "=== Deploy finished: {} completed, {} warnings, {} errors ===",
            completed.len(),
            warnings.len(),
            errors.len()
        ),
    );

    DeploySummary {
        ok,
        completed_steps: completed,
        warnings,
        errors,
    }
}

async fn start_tailscale_only(app: &AppHandle) -> Result<String, String> {
    let bin = find_tailscale_bin().ok_or("Official Tailscale binary not found")?;
    #[cfg(target_os = "macos")]
    {
        let _ = run_cmd("open", &["-a", "Tailscale"], 5).await;
    }
    let out = run_cmd_streaming(app, &bin, &["up"], 30).await?;
    if out.success() {
        Ok("Official Tailscale started (`tailscale up`)".to_string())
    } else {
        Err(format!(
            "Tailscale up returned {}: {}",
            out.code,
            out.combined()
        ))
    }
}

async fn ensure_tailscale(app: &AppHandle, start_after: bool) -> Result<String, String> {
    if let Some(bin) = find_tailscale_bin() {
        emit_log(app, "success", format!("Tailscale already installed at {}", bin));
        if start_after {
            let _ = start_tailscale_only(app).await;
        }
        return Ok(format!("Already installed ({})", bin));
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(brew) = find_brew_bin() {
            let out = run_cmd_streaming(app, &brew, &["install", "--cask", "tailscale"], 300).await?;
            if !out.success() {
                return Err(format!("Homebrew install tailscale failed: {}", out.combined()));
            }
            if start_after {
                let _ = run_cmd("open", &["-a", "Tailscale"], 5).await;
            }
            return Ok("Installed Tailscale via Homebrew Cask".to_string());
        } else {
            return Err(
                "Homebrew not found. Download official Tailscale for macOS from https://tailscale.com/download/mac"
                    .to_string(),
            );
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(winget) = find_in_path("winget.exe") {
            let out = run_cmd_streaming(
                app,
                &winget,
                &[
                    "install",
                    "--id",
                    "Tailscale.Tailscale",
                    "-e",
                    "--accept-package-agreements",
                    "--accept-source-agreements",
                ],
                300,
            )
            .await?;
            if out.success() {
                if start_after {
                    let _ = start_tailscale_only(app).await;
                }
                return Ok("Installed Tailscale via winget".to_string());
            }
        }
        // Fallback: download official Tailscale MSI installer via PowerShell
        let ps_script = r#"
$url = "https://pkgs.tailscale.com/stable/tailscale-setup-latest.exe"
$dest = "$env:TEMP\tailscale-setup-latest.exe"
Invoke-WebRequest -Uri $url -OutFile $dest
Start-Process -FilePath $dest -Verb RunAs -Wait
"#;
        let out = run_cmd_streaming(
            app,
            "powershell",
            &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", ps_script],
            300,
        )
        .await?;
        if out.success() {
            if start_after {
                let _ = start_tailscale_only(app).await;
            }
            Ok("Installed Tailscale via official Windows installer".to_string())
        } else {
            Err(format!("Tailscale Windows install failed: {}", out.combined()))
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("Unsupported OS for automatic Tailscale deployment".to_string())
    }
}

async fn ensure_moonlight(app: &AppHandle) -> Result<String, String> {
    if let Some(bin) = find_moonlight_bin() {
        emit_log(app, "success", format!("Moonlight already installed at {}", bin));
        return Ok(format!("Already installed ({})", bin));
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(brew) = find_brew_bin() {
            let out = run_cmd_streaming(app, &brew, &["install", "--cask", "moonlight"], 300).await?;
            if out.success() {
                return Ok("Installed Moonlight via Homebrew Cask".to_string());
            }
            emit_log(app, "warn", "Homebrew failed, trying GitHub Releases fallback...");
        }
        // Official GitHub Releases DMG fallback
        let script = r#"
set -e
DMG_URL=$(curl -fsSL https://api.github.com/repos/moonlight-stream/moonlight-qt/releases/latest | grep -Eo 'https://[^"]+\.dmg' | head -n 1)
if [ -z "$DMG_URL" ]; then echo "Failed to resolve Moonlight DMG URL" >&2; exit 1; fi
echo "Downloading $DMG_URL"
TMP_DMG="/tmp/Moonlight-latest.dmg"
curl -fL "$DMG_URL" -o "$TMP_DMG"
MOUNT_DIR=$(hdiutil attach "$TMP_DMG" -nobrowse | grep '/Volumes/' | awk '{print substr($0, index($0, "/Volumes/"))}')
cp -R "$MOUNT_DIR/Moonlight.app" /Applications/
hdiutil detach "$MOUNT_DIR" -quiet || true
rm -f "$TMP_DMG"
echo "Moonlight.app installed to /Applications/"
"#;
        let out = run_cmd_streaming(app, "/bin/bash", &["-c", script], 300).await?;
        if out.success() {
            Ok("Installed Moonlight from GitHub Releases DMG".to_string())
        } else {
            Err(format!("Moonlight macOS install failed: {}", out.combined()))
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(winget) = find_in_path("winget.exe") {
            let out = run_cmd_streaming(
                app,
                &winget,
                &[
                    "install",
                    "--id",
                    "MoonlightGameStreamingProject.Moonlight",
                    "-e",
                    "--accept-package-agreements",
                    "--accept-source-agreements",
                ],
                300,
            )
            .await?;
            if out.success() {
                return Ok("Installed Moonlight via winget".to_string());
            }
        }
        let ps_script = r#"
$rel = Invoke-RestMethod -Uri "https://api.github.com/repos/moonlight-stream/moonlight-qt/releases/latest"
$asset = $rel.assets | Where-Object { $_.name -match "MoonlightSetup-.*\.exe$" } | Select-Object -First 1
if (-not $asset) { throw "No MoonlightSetup exe asset found" }
$dest = "$env:TEMP\$($asset.name)"
Write-Output "Downloading $($asset.browser_download_url)"
Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $dest
Start-Process -FilePath $dest -Verb RunAs -Wait
"#;
        let out = run_cmd_streaming(
            app,
            "powershell",
            &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", ps_script],
            300,
        )
        .await?;
        if out.success() {
            Ok("Installed Moonlight from GitHub Releases".to_string())
        } else {
            Err(format!("Moonlight Windows install failed: {}", out.combined()))
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("Unsupported OS for automatic Moonlight deployment".to_string())
    }
}

async fn ensure_host(
    app: &AppHandle,
    req: &DeployRequest,
    warnings: &mut Vec<String>,
) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        if req.host_engine == HostEngine::Apollo {
            let msg = "Apollo SudoVDA is Windows-only; switching macOS Host deployment to official Sunshine.";
            emit_log(app, "warn", msg);
            warnings.push(msg.to_string());
        }
        if let Some(bin) = find_sunshine_bin() {
            emit_log(app, "success", format!("Sunshine already installed at {}", bin));
            return Ok(format!("Sunshine already installed ({})", bin));
        }
        let brew = find_brew_bin()
            .ok_or("Homebrew is required to install Sunshine on macOS (https://brew.sh)")?;
        let tap = run_cmd_streaming(app, &brew, &["tap", "LizardByte/homebrew"], 120).await?;
        if !tap.success() {
            return Err(format!("brew tap LizardByte/homebrew failed: {}", tap.combined()));
        }
        // Homebrew 7+ requires trusting the tap (formula conflicts also inspect sibling formulae in the tap)
        let _ = run_cmd_streaming(app, &brew, &["trust", "lizardbyte/homebrew"], 30).await;
        let install = run_cmd_streaming(
            app,
            &brew,
            &["install", "lizardbyte/homebrew/sunshine"],
            600,
        )
        .await?;
        if !install.success() {
            return Err(format!("brew install sunshine failed: {}", install.combined()));
        }
        let _ = run_cmd_streaming(app, &brew, &["services", "start", "sunshine"], 30).await;
        Ok("Installed and started Sunshine via Homebrew".to_string())
    }

    #[cfg(target_os = "windows")]
    {
        match req.host_engine {
            HostEngine::Apollo => {
                // 1. Optional backup & stop legacy Sunshine to avoid port collision
                if req.backup_existing_sunshine && find_sunshine_bin().is_some() {
                    emit_log(
                        app,
                        "info",
                        "Backing up existing Sunshine config and stopping legacy Sunshine service...",
                    );
                    let backup_ps = r#"
$src = "C:\Program Files\Sunshine\config"
if (Test-Path $src) {
  $ts = Get-Date -Format "yyyyMMdd-HHmmss"
  $dst = "$env:USERPROFILE\Desktop\TailStream-Sunshine-Backup-$ts"
  Copy-Item -Path $src -Destination $dst -Recurse -Force
  Write-Output "Backed up Sunshine config to $dst"
}
$svc = Get-Service -Name SunshineService,sunshinesvc -ErrorAction SilentlyContinue
if ($svc) {
  Write-Output "Stopping existing Sunshine service..."
  Start-Process powershell -Verb RunAs -Wait -ArgumentList "-NoProfile -Command `"Stop-Service -Name SunshineService,sunshinesvc -Force -ErrorAction SilentlyContinue; Set-Service -Name SunshineService,sunshinesvc -StartupType Disabled -ErrorAction SilentlyContinue`""
}
"#;
                    let _ = run_cmd_streaming(
                        app,
                        "powershell",
                        &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", backup_ps],
                        90,
                    )
                    .await;
                }

                if let Some(bin) = find_apollo_bin() {
                    emit_log(app, "success", format!("Apollo already installed at {}", bin));
                    return Ok(format!("Apollo already installed ({})", bin));
                }

                if let Some(winget) = find_in_path("winget.exe") {
                    let out = run_cmd_streaming(
                        app,
                        &winget,
                        &[
                            "install",
                            "--id",
                            "ClassicOldSong.Apollo",
                            "-e",
                            "--accept-package-agreements",
                            "--accept-source-agreements",
                        ],
                        360,
                    )
                    .await?;
                    if out.success() {
                        return Ok(
                            "Installed Apollo (with SudoVDA virtual display) via winget".to_string()
                        );
                    }
                    emit_log(app, "warn", "winget Apollo failed, falling back to GitHub Releases...");
                }

                let ps_script = r#"
$rel = Invoke-RestMethod -Uri "https://api.github.com/repos/ClassicOldSong/Apollo/releases/latest"
$asset = $rel.assets | Where-Object { $_.name -match "windows.*\.exe$" -or $_.name -match "Apollo.*installer.*\.exe$" -or $_.name -match "\.exe$" } | Select-Object -First 1
if (-not $asset) { throw "No Apollo Windows installer exe found in latest release" }
$dest = "$env:TEMP\$($asset.name)"
Write-Output "Downloading $($asset.browser_download_url)"
Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $dest
Write-Output "Launching Apollo installer (please accept UAC and keep SudoVDA checked)..."
Start-Process -FilePath $dest -Verb RunAs -Wait
"#;
                let out = run_cmd_streaming(
                    app,
                    "powershell",
                    &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", ps_script],
                    420,
                )
                .await?;
                if out.success() {
                    Ok("Installed Apollo from official GitHub Releases".to_string())
                } else {
                    Err(format!("Apollo installation failed: {}", out.combined()))
                }
            }
            HostEngine::Sunshine => {
                if let Some(bin) = find_sunshine_bin() {
                    emit_log(app, "success", format!("Sunshine already installed at {}", bin));
                } else if let Some(winget) = find_in_path("winget.exe") {
                    let out = run_cmd_streaming(
                        app,
                        &winget,
                        &[
                            "install",
                            "--id",
                            "LizardByte.Sunshine",
                            "-e",
                            "--accept-package-agreements",
                            "--accept-source-agreements",
                        ],
                        360,
                    )
                    .await?;
                    if !out.success() {
                        return Err(format!("winget Sunshine failed: {}", out.combined()));
                    }
                } else {
                    let ps_script = r#"
$rel = Invoke-RestMethod -Uri "https://api.github.com/repos/LizardByte/Sunshine/releases/latest"
$asset = $rel.assets | Where-Object { $_.name -match "sunshine-windows-installer\.exe$" } | Select-Object -First 1
if (-not $asset) { throw "No Sunshine installer found" }
$dest = "$env:TEMP\$($asset.name)"
Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $dest
Start-Process -FilePath $dest -Verb RunAs -Wait
"#;
                    let out = run_cmd_streaming(
                        app,
                        "powershell",
                        &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", ps_script],
                        360,
                    )
                    .await?;
                    if !out.success() {
                        return Err(format!("Sunshine install failed: {}", out.combined()));
                    }
                }

                if req.install_vdd_for_sunshine {
                    emit_log(
                        app,
                        "info",
                        "Downloading Virtual-Display-Driver (VDD) for headless Sunshine streaming...",
                    );
                    let vdd_ps = r#"
$rel = Invoke-RestMethod -Uri "https://api.github.com/repos/VirtualDrivers/Virtual-Display-Driver/releases/latest"
$asset = $rel.assets | Where-Object { $_.name -match "\.exe$" } | Select-Object -First 1
if ($asset) {
  $dest = "$env:TEMP\$($asset.name)"
  Write-Output "Downloading $($asset.browser_download_url)"
  Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $dest
  Start-Process -FilePath $dest -Verb RunAs -Wait
} else {
  Write-Output "No standalone VDD .exe found; please install manually from https://github.com/VirtualDrivers/Virtual-Display-Driver/releases"
}
"#;
                    let vdd_out = run_cmd_streaming(
                        app,
                        "powershell",
                        &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", vdd_ps],
                        300,
                    )
                    .await;
                    if let Err(e) = vdd_out {
                        warnings.push(format!("VDD install warning: {}", e));
                    }
                }

                Ok("Sunshine deployed on Windows".to_string())
            }
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (app, req, warnings);
        Err("Unsupported OS for automatic host deployment".to_string())
    }
}

#[cfg(target_os = "windows")]
pub async fn configure_windows_firewall(app: &AppHandle) -> Result<String, String> {
    let inner = r#"
New-NetFirewallRule -DisplayName 'TailStream Apollo/Sunshine TCP' -Direction Inbound -Action Allow -Protocol TCP -LocalPort 47984,47989,47990,48010 -Profile Any -ErrorAction SilentlyContinue | Out-Null;
New-NetFirewallRule -DisplayName 'TailStream Apollo/Sunshine UDP' -Direction Inbound -Action Allow -Protocol UDP -LocalPort 47998,47999,48000,48002,48010 -Profile Any -ErrorAction SilentlyContinue | Out-Null
"#;
    let wrapper = format!(
        "Start-Process powershell -Verb RunAs -Wait -ArgumentList '-NoProfile -Command \"{}\"'",
        inner.trim().replace('\n', " ")
    );
    let out = run_cmd_streaming(
        app,
        "powershell",
        &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &wrapper],
        60,
    )
    .await?;
    if out.success() {
        Ok("Added Private+Public inbound firewall rules for TCP 47984/47989/47990/48010 & UDP 47998-48010".to_string())
    } else {
        Err(format!("Firewall config failed: {}", out.combined()))
    }
}

#[cfg(target_os = "windows")]
pub async fn disable_windows_ac_sleep(app: &AppHandle) -> Result<String, String> {
    let wrapper = "Start-Process powershell -Verb RunAs -Wait -ArgumentList '-NoProfile -Command \"powercfg /change standby-timeout-ac 0; powercfg /change hibernate-timeout-ac 0\"'";
    let out = run_cmd_streaming(
        app,
        "powershell",
        &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", wrapper],
        60,
    )
    .await?;
    if out.success() {
        Ok("Disabled AC Sleep and Hibernate (`powercfg` set to 0)".to_string())
    } else {
        Err(format!("Power config failed: {}", out.combined()))
    }
}
