import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { checkVersion, classify, collectAssets, latestJson, releaseNotes, workspaceVersion } from "./release.mjs";

const changelog = "# Changelog\n\n## 1.1.0\n\n- New\n\n## 1.0.0\n\n- First\n";

test("release notes come from the section of the version", () => {
  assert.equal(releaseNotes(changelog, "v1.0.0"), "- First");
  assert.equal(releaseNotes(changelog, "v1.1.0-beta.1"), "- New");
  assert.equal(releaseNotes(changelog, "v2.0.0"), "");
});

const cargo = '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "1.0.0"\nedition = "2024"\n';

test("the tag must match Cargo.toml", () => {
  assert.equal(workspaceVersion(cargo), "1.0.0");
  assert.deepEqual(checkVersion("v1.0.0", cargo), []);
  assert.equal(checkVersion("v1.0.1", cargo).length, 1);
  assert.equal(checkVersion("v1.0.0-beta.1", cargo).length, 1);
});

test("bundles get stable names that the in-app update rules recognise", () => {
  assert.deepEqual(classify("RatioMaster.RUST_1.0.0_x64-setup.exe", "1.0.0").name, "RatioMaster.RUST_1.0.0_x64-setup.exe");
  assert.equal(classify("RatioMaster.RUST.app.tar.gz", "1.0.0").name, "RatioMaster.RUST_1.0.0_universal.app.tar.gz");
  assert.equal(classify("RatioMaster.RUST_1.0.0_amd64.deb", "1.0.0").keys[0], "linux-x86_64-deb");
  assert.equal(classify("ratiomaster-rust_1.0.0_x64-setup.exe", "1.0.0").name, "RatioMaster.RUST_1.0.0_x64-setup.exe");
  assert.equal(classify("ratiomaster-rust_1.0.0_x86_64.AppImage", "1.0.0").name, "RatioMaster.RUST_1.0.0_amd64.AppImage");
  assert.equal(classify("RatioMaster.RUST_1.0.0_x64-setup.exe.sig", "1.0.0"), null);
});

test("collected assets and their signatures make the latest.json of the tag", () => {
  const bundle = mkdtempSync(join(tmpdir(), "bundle-"));
  mkdirSync(join(bundle, "nsis"));
  writeFileSync(join(bundle, "nsis", "RatioMaster.RUST_1.0.0_x64-setup.exe"), "exe");
  writeFileSync(join(bundle, "nsis", "RatioMaster.RUST_1.0.0_x64-setup.exe.sig"), "SIG\n");
  const output = mkdtempSync(join(tmpdir(), "assets-"));
  const fragment = collectAssets(bundle, "1.0.0", output);
  assert.ok(readdirSync(output).includes("RatioMaster.RUST_1.0.0_x64-setup.exe.sig"));
  const latest = latestJson([fragment], "v1.0.0", "- First", new Date("2027-01-01T00:00:00Z"));
  assert.equal(latest.version, "1.0.0");
  assert.equal(latest.platforms["windows-x86_64"].signature, "SIG");
  assert.equal(
    latest.platforms["windows-x86_64-nsis"].url,
    "https://github.com/tbavard/RatioMaster.RUST/releases/download/v1.0.0/RatioMaster.RUST_1.0.0_x64-setup.exe",
  );
});
