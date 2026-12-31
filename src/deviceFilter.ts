export interface DeviceIdentity {
  ip: string;
  hostName: string;
  dnsName?: string;
  os: string;
}

function nameKey(value: string): string {
  let name = value.normalize("NFKC").trim().toLowerCase().replace(/\.$/, "");
  if (name.endsWith(".ts.net")) name = name.split(".")[0];
  name = name.replace(/\.local$/, "").replace(/^(?:ferry|tailstream)[\s_-]+/, "");
  return name.replace(/[^\p{L}\p{N}]/gu, "");
}

function osKey(value: string): string {
  const os = value.toLowerCase().replace(/[^a-z0-9]/g, "");
  if (["macos", "macosx", "osx", "darwin", "mac"].includes(os)) return "macos";
  if (os.startsWith("win")) return "windows";
  if (["ios", "ipados", "iphone", "ipad"].includes(os) || os.startsWith("android")) return "mobile";
  return os;
}

export function createSelfMobileFilter(
  localNames: (string | null | undefined)[],
  localIps: (string | null | undefined)[],
  localOs: string,
): (device: DeviceIdentity) => boolean {
  const genericNames = new Set(["macos", "windows", "linux", "darwin", "unknown", "unknownhost", "localhost"]);
  const names = new Set(localNames.filter((v): v is string => Boolean(v)).map(nameKey)
    .filter((v) => v && !genericNames.has(v)));
  const ips = new Set(localIps.filter((v): v is string => Boolean(v)).map((v) => v.trim()));
  const os = osKey(localOs);
  return (device) => {
    if (ips.has(device.ip.trim())) return true;
    const peerOs = osKey(device.os);
    if (peerOs === "mobile") return true;
    // Exact normalized aliases, never substring guesses (another Mac with a
    // similar name is still a legitimate remote device).
    const sameName = [device.hostName, device.dnsName || ""].some((n) => names.has(nameKey(n)));
    return sameName && (!os || !peerOs || peerOs === "unknown" || peerOs === os);
  };
}
