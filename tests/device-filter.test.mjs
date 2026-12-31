import test from "node:test";
import assert from "node:assert/strict";
import { createSelfMobileFilter } from "../src/deviceFilter.ts";

const hide = createSelfMobileFilter(
  ["DemodeMacBook-Pro.local", "Demo的MacBook Pro", "tailstream-macos"],
  ["100.64.1.1", "100.98.1.1", "192.168.1.5"], "macos",
);
test("hides exact local computer names including Ferry and Tailscale aliases", () => {
  assert.equal(hide({ip:"100.69.1.1",hostName:"Ferry-Demo的MacBook Pro",os:"macOS"}),true);
  assert.equal(hide({ip:"100.98.1.1",hostName:"unrelated alias",os:"macOS"}),true);
  assert.equal(hide({ip:"100.78.1.1",hostName:"Demo的MacBook Pro",os:"Mac OS X"}),true);
  assert.equal(hide({ip:"192.168.1.5",hostName:"saved LAN",os:"unknown"}),true);
  assert.equal(hide({ip:"100.69.1.2",hostName:"ferry-demodemacbook-pro",os:"darwin"}),true);
});
test("hides phones/tablets regardless of capitalization", () => {
  for (const os of ["iOS","Android","iPadOS","iPhone"]) {
    assert.equal(hide({ip:"100.100.1.2",hostName:"mobile",os}),true);
  }
});
test("does not hide similar names, remote Macs, or Windows", () => {
  for (const device of [
    {ip:"100.78.1.2",hostName:"Demo_WorkPC",os:"windows"},
    {ip:"100.78.1.3",hostName:"Demo的MacBook Pro 2",os:"macos"},
    {ip:"100.78.1.4",hostName:"tailstream-macos",os:"macos"},
    {ip:"100.78.1.5",hostName:"Demo的MacBook Pro",os:"windows"},
  ]) assert.equal(hide(device),false);
});
