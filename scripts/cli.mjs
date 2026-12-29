// node scripts/cli.mjs <check-version|notes|collect|latest> ...
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { checkVersion, collectAssets, latestJson, releaseNotes, workspaceVersion } from "./release.mjs";

const [command, ...args] = process.argv.slice(2);

switch (command) {
  case "check-version": {
    const errors = checkVersion(args[0], readFileSync("Cargo.toml", "utf8"), readFileSync("package.json", "utf8"));
    for (const error of errors) console.error(error);
    process.exit(errors.length ? 1 : 0);
    break;
  }
  case "notes": {
    const notes = releaseNotes(readFileSync("CHANGELOG.md", "utf8"), args[0]);
    if (!notes) {
      console.error("CHANGELOG.md has no '## X.Y.Z' section.");
      process.exit(1);
    }
    writeFileSync(args[1], notes + "\n");
    break;
  }
  case "collect": {
    const version = args[2] ?? workspaceVersion(readFileSync("Cargo.toml", "utf8"));
    console.log(JSON.stringify(collectAssets(args[0], version, args[1]), null, 2));
    break;
  }
  case "latest": {
    const [directory, tag, notesFile] = args;
    const fragments = readdirSync(directory)
      .filter((file) => file.startsWith("fragment-"))
      .map((file) => JSON.parse(readFileSync(join(directory, file), "utf8")));
    const latest = latestJson(fragments, tag, readFileSync(notesFile, "utf8").trim());
    writeFileSync(join(directory, "latest.json"), JSON.stringify(latest, null, 2));
    break;
  }
  default:
    console.error("Unknown command.");
    process.exit(2);
}
