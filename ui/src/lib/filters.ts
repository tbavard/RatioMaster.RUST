import type { LogEntryView } from "./bindings/LogEntryView";
import type { TorrentStatus } from "./bindings/TorrentStatus";

export type Filter = "all" | "active" | "errors" | "stopped";

export const ALL_SOURCES = "All sources";

export function matchesTorrent(name: string, status: TorrentStatus, filter: Filter, search: string): boolean {
  const statusOk =
    filter === "all" ||
    (filter === "active" && status === "active") ||
    (filter === "errors" && (status === "retrying" || status === "refused")) ||
    (filter === "stopped" && status === "stopped");
  const text = search.trim().toLowerCase();
  return statusOk && (text.length === 0 || name.toLowerCase().includes(text));
}

export function matchesLog(entry: LogEntryView, source: string, onlyProblems: boolean, search: string): boolean {
  if (onlyProblems && !entry.warning && !entry.error) return false;
  if (source !== ALL_SOURCES && entry.source !== source) return false;
  const text = search.trim().toLowerCase();
  return text.length === 0 || entry.message.toLowerCase().includes(text) || entry.source.toLowerCase().includes(text);
}

/** The sources of the log: the application, then every torrent in order of first appearance. */
export function logSources(entries: LogEntryView[], known: string[]): string[] {
  const sources = [...known];
  for (const entry of entries) {
    if (entry.isTorrent && !sources.includes(entry.source)) sources.push(entry.source);
  }
  return sources;
}
