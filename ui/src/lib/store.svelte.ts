import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { api } from "./api";
import type { AddResult } from "./bindings/AddResult";
import type { AppSettings } from "./bindings/AppSettings";
import type { ClientFamily } from "./bindings/ClientFamily";
import type { LogEntryView } from "./bindings/LogEntryView";
import type { TorrentTotals } from "./bindings/TorrentTotals";
import type { TorrentView } from "./bindings/TorrentView";
import type { TorrentsUpdate } from "./bindings/TorrentsUpdate";
import type { UpdateView } from "./bindings/UpdateView";
import { showError } from "./dialogs.svelte";
import { ALL_SOURCES, type Filter } from "./filters";

export type Page = "torrents" | "log" | "settings" | "about";

const LOG_CAPACITY = 2000;

export const app = $state({
  ready: false,
  version: "",
  platform: "windows",
  settings: null as AppSettings | null,
  proxyPassword: "",
  passwordInFile: false,
  families: [] as ClientFamily[],
  clientsFile: "",
  memoryReadAvailable: true,
  trayAvailable: true,
  update: null as UpdateView | null,
  closing: false,
  dropping: false,
});

export const torrents = $state({
  byId: {} as Record<string, TorrentView>,
  order: [] as string[],
  totals: null as TorrentTotals | null,
});

export const logStore = $state({ entries: [] as LogEntryView[], sources: [ALL_SOURCES, "Application"] as string[] });

export const ui = $state({
  page: "torrents" as Page,
  filter: "all" as Filter,
  search: "",
  selectedId: null as string | null,
});

function applyUpdate(update: TorrentsUpdate) {
  for (const id of update.removed) delete torrents.byId[id];
  for (const view of update.updated) torrents.byId[view.id] = view;
  if (update.order) torrents.order = update.order;
  torrents.totals = update.totals;
}

function appendLog(entries: LogEntryView[]) {
  logStore.entries.push(...entries);
  if (logStore.entries.length > LOG_CAPACITY) logStore.entries.splice(0, logStore.entries.length - LOG_CAPACITY);
  for (const entry of entries) {
    if (entry.isTorrent && !logStore.sources.includes(entry.source)) logStore.sources.push(entry.source);
  }
}

/** Shows what an add did: selects the torrent, and explains the files that could not be read. */
export async function afterAdd(result: AddResult | undefined) {
  if (!result) return;
  if (result.selectId) {
    const view = torrents.byId[result.selectId];
    ui.selectedId = result.selectId;
    if (view && ui.filter !== "all") ui.filter = "all";
    ui.search = "";
    ui.page = "torrents";
  }
  for (const error of result.errors) await showError("Cannot open torrent", `${error.file}\n\n${error.message}`);
}

export async function dropFiles(paths: string[]) {
  const files = paths.filter((p) => p.toLowerCase().endsWith(".torrent"));
  if (files.length === 0) {
    await showError("No torrent file", "Only .torrent files can be added. Folders and other files are ignored.");
    return;
  }
  await afterAdd(await api.addFiles(files));
}

export function applyTheme(settings: AppSettings | null) {
  const theme = settings?.Theme ?? "System";
  document.documentElement.dataset.theme = theme.toLowerCase();
}

export async function initialize() {
  window.addEventListener("error", (event) => api.reportError(String(event.error ?? event.message)));
  window.addEventListener("unhandledrejection", (event) => api.reportError(String(event.reason)));
  await listen<TorrentsUpdate>("torrents:changed", (event) => applyUpdate(event.payload));
  await listen<AddResult>("torrents:added", (event) => afterAdd(event.payload));
  await listen<LogEntryView[]>("log:appended", (event) => appendLog(event.payload));
  await listen("log:cleared", () => {
    logStore.entries = [];
  });
  await listen<UpdateView>("update:state", (event) => {
    app.update = event.payload;
  });
  await listen("app:closing", () => {
    app.closing = true;
  });
  await getCurrentWebview().onDragDropEvent((event) => {
    if (event.payload.type === "enter" || event.payload.type === "over") app.dropping = true;
    else if (event.payload.type === "leave") app.dropping = false;
    else if (event.payload.type === "drop") {
      app.dropping = false;
      dropFiles(event.payload.paths);
    }
  });

  const state = await api.initialState();
  Object.assign(app, {
    version: state.version,
    platform: state.platform,
    settings: state.settings,
    proxyPassword: state.proxyPassword,
    passwordInFile: state.passwordInFile,
    families: state.families,
    clientsFile: state.clientsFile,
    memoryReadAvailable: state.memoryReadAvailable,
    trayAvailable: state.trayAvailable,
    update: state.update,
  });
  if (state.accent) document.documentElement.style.setProperty("--accent", state.accent);
  document.documentElement.dataset.platform = state.platform;
  applyTheme(state.settings);
  applyUpdate(state.torrents);
  appendLog(state.log);
  app.ready = true;
  await api.uiReady();
}

/** Words that differ between systems. */
export function wording() {
  const platform = app.platform;
  return {
    tray: platform === "macos" ? "menu bar" : platform === "linux" ? "system tray" : "notification area",
    login: platform === "windows" ? "Start RatioMaster.RUST when I sign in to Windows" : "Start RatioMaster.RUST when I log in",
    firewall:
      platform === "windows"
        ? " (Windows may ask to allow the firewall)"
        : platform === "macos"
          ? " (macOS may ask to allow incoming connections)"
          : "",
  };
}
