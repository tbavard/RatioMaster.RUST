import { describe, expect, it } from "vitest";
import type { LogEntryView } from "./bindings/LogEntryView";
import { ALL_SOURCES, logSources, matchesLog, matchesTorrent } from "./filters";

const entry = (over: Partial<LogEntryView>): LogEntryView => ({
  id: "1",
  time: "21:37:54",
  level: "INFO",
  warning: false,
  error: false,
  source: "Application",
  isTorrent: false,
  colorIndex: 0,
  message: "started",
  ...over,
});

describe("torrent filter", () => {
  it("follows the status of each view", () => {
    expect(matchesTorrent("a", "active", "active", "")).toBe(true);
    expect(matchesTorrent("a", "retrying", "errors", "")).toBe(true);
    expect(matchesTorrent("a", "refused", "errors", "")).toBe(true);
    expect(matchesTorrent("a", "stopped", "active", "")).toBe(false);
    expect(matchesTorrent("a", "stopped", "stopped", "")).toBe(true);
    expect(matchesTorrent("a", "refused", "all", "")).toBe(true);
  });

  it("searches the name, trimmed and ignoring case", () => {
    expect(matchesTorrent("Ubuntu 24.04", "active", "all", "  ubuntu ")).toBe(true);
    expect(matchesTorrent("Ubuntu 24.04", "active", "all", "debian")).toBe(false);
  });
});

describe("log filter", () => {
  it("keeps only warnings and errors when asked", () => {
    expect(matchesLog(entry({}), ALL_SOURCES, true, "")).toBe(false);
    expect(matchesLog(entry({ warning: true }), ALL_SOURCES, true, "")).toBe(true);
    expect(matchesLog(entry({ error: true }), ALL_SOURCES, true, "")).toBe(true);
  });

  it("filters by source", () => {
    const torrent = entry({ source: "Ubuntu", isTorrent: true });
    expect(matchesLog(torrent, "Ubuntu", false, "")).toBe(true);
    expect(matchesLog(torrent, "Application", false, "")).toBe(false);
    expect(matchesLog(entry({}), "Application", false, "")).toBe(true);
  });

  it("searches the message and the source", () => {
    expect(matchesLog(entry({ message: "Announce failed" }), ALL_SOURCES, false, " FAILED ")).toBe(true);
    expect(matchesLog(entry({ source: "Ubuntu", isTorrent: true }), ALL_SOURCES, false, "ubu")).toBe(true);
    expect(matchesLog(entry({}), ALL_SOURCES, false, "nothing")).toBe(false);
  });

  it("lists torrent sources once, in order of appearance", () => {
    const entries = [entry({ source: "B", isTorrent: true }), entry({}), entry({ source: "A", isTorrent: true }), entry({ source: "B", isTorrent: true })];
    expect(logSources(entries, [ALL_SOURCES, "Application"])).toEqual([ALL_SOURCES, "Application", "B", "A"]);
  });
});
