// Release helpers used by .github/workflows/release.yml; each function is tested in release.test.mjs.
import { copyFileSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";

export const PRODUCT = "RatioMaster.RUST";
export const REPOSITORY = "tbavard/RatioMaster.RUST";

/** The "## X.Y.Z" section of the changelog; a pre-release tag uses the section of its version. */
export function releaseNotes(changelog, tag) {
  const version = tag.replace(/^v/, "").split("-")[0];
  const lines = changelog.split(/\r?\n/);
  const start = lines.findIndex((line) => line.trim() === `## ${version}`);
  if (start < 0) return "";
  const end = lines.findIndex((line, index) => index > start && line.startsWith("## "));
  return lines
    .slice(start + 1, end < 0 ? undefined : end)
    .join("\n")
    .trim();
}

export function workspaceVersion(cargoToml) {
  const section = cargoToml.split(/^\[workspace\.package\]/m)[1] ?? "";
  return section.match(/^version\s*=\s*"([^"]+)"/m)?.[1] ?? "";
}

/** The tag must name the version of Cargo.toml and package.json, pre-release suffix included. */
export function checkVersion(tag, cargoToml, packageJson) {
  const tagVersion = tag.replace(/^v/, "");
  const cargo = workspaceVersion(cargoToml);
  const npm = JSON.parse(packageJson).version;
  const errors = [];
  if (cargo !== tagVersion) errors.push(`Tag ${tag} does not match version ${cargo} in Cargo.toml.`);
  if (npm !== tagVersion) errors.push(`Tag ${tag} does not match version ${npm} in package.json.`);
  return errors;
}

const KINDS = [
  { suffix: "-setup.exe", name: (v) => `${PRODUCT}_${v}_x64-setup.exe`, keys: ["windows-x86_64", "windows-x86_64-nsis"] },
  { suffix: ".AppImage", name: (v) => `${PRODUCT}_${v}_amd64.AppImage`, keys: ["linux-x86_64", "linux-x86_64-appimage"] },
  { suffix: ".deb", name: (v) => `${PRODUCT}_${v}_amd64.deb`, keys: ["linux-x86_64-deb"] },
  {
    suffix: ".app.tar.gz",
    name: (v) => `${PRODUCT}_${v}_universal.app.tar.gz`,
    keys: ["darwin-aarch64", "darwin-x86_64", "darwin-aarch64-app", "darwin-x86_64-app"],
  },
  { suffix: ".dmg", name: (v) => `${PRODUCT}_${v}_universal.dmg`, keys: [] },
];

/** The stable release name of a bundle file, and the updater platforms it serves. */
export function classify(file, version) {
  const kind = KINDS.find((k) => file.endsWith(k.suffix));
  return kind ? { name: kind.name(version), keys: kind.keys } : null;
}

function walk(directory) {
  return readdirSync(directory).flatMap((entry) => {
    const path = join(directory, entry);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}

/** Copies the bundles under stable names into `output` and writes fragment.json with their signatures. */
export function collectAssets(bundleDirectory, version, output) {
  mkdirSync(output, { recursive: true });
  const fragment = {};
  for (const path of walk(bundleDirectory)) {
    const kind = classify(basename(path), version);
    if (!kind) continue;
    copyFileSync(path, join(output, kind.name));
    let signature = null;
    try {
      signature = readFileSync(`${path}.sig`, "utf8").trim();
      copyFileSync(`${path}.sig`, join(output, `${kind.name}.sig`));
    } catch {
      // Only updater bundles are signed; the dmg is not.
    }
    if (signature) for (const key of kind.keys) fragment[key] = { file: kind.name, signature };
  }
  writeFileSync(join(output, `fragment-${process.platform}.json`), JSON.stringify(fragment, null, 2));
  return fragment;
}

/** The manifest the updater reads; every address points at the files of this tag. */
export function latestJson(fragments, tag, notes, date = new Date()) {
  const platforms = {};
  for (const fragment of fragments) {
    for (const [key, { file, signature }] of Object.entries(fragment)) {
      platforms[key] = { signature, url: `https://github.com/${REPOSITORY}/releases/download/${tag}/${file}` };
    }
  }
  return { version: tag.replace(/^v/, ""), notes, pub_date: date.toISOString(), platforms };
}
