import { invoke } from "@tauri-apps/api/core";
import type { AddResult } from "./bindings/AddResult";
import type { AppSettings } from "./bindings/AppSettings";
import type { CommandError } from "./bindings/CommandError";
import type { InitialState } from "./bindings/InitialState";
import type { ReorderKind } from "./bindings/ReorderKind";
import type { TorrentOptions } from "./bindings/TorrentOptions";
import { showError } from "./dialogs.svelte";

/** Runs a command; a refusal of the Rust side is shown in a dialog and gives undefined. */
async function call<T>(command: string, args?: Record<string, unknown>): Promise<T | undefined> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    const failure = error as CommandError | string;
    if (typeof failure === "string") await showError("Something went wrong", failure);
    else await showError(failure.title, failure.message);
    return undefined;
  }
}

export const api = {
  initialState: () => invoke<InitialState>("get_initial_state"),
  uiReady: () => invoke("ui_ready"),
  reportError: (message: string) => invoke("report_ui_error", { message }).catch(() => {}),
  exit: () => call("exit_app"),
  addDialog: () => call<AddResult>("add_torrents_dialog"),
  addFiles: (paths: string[]) => call<AddResult>("add_torrent_files", { paths }),
  start: (id: string) => call("start", { id }),
  stop: (id: string) => call("stop", { id }),
  announce: (id: string) => call("announce", { id }),
  remove: (id: string) => call("remove", { id }),
  startAll: () => call("start_all"),
  stopAll: () => call("stop_all"),
  announceAll: () => call("announce_all"),
  removeAll: () => call("remove_all"),
  reorder: (kind: ReorderKind) => call("reorder", { kind }),
  setOptions: (id: string, options: TorrentOptions) => call("set_torrent_options", { id, options }),
  readIdentity: (id: string) => call("read_identity", { id }),
  clearIdentity: (id: string) => call("clear_identity", { id }),
  copyText: (text: string) => call("copy_text", { text }),
  logCopy: (entryIds: string[]) => call("log_copy", { entryIds }),
  logSave: (entryIds: string[]) => call("log_save", { entryIds }),
  logClear: () => call("log_clear"),
  updateSettings: (settings: AppSettings) => call<AppSettings>("update_settings", { settings }),
  setProxyPassword: (password: string) => call("set_proxy_password", { password }),
  editClientsFile: () => call("edit_clients_file"),
  checkForUpdates: () => call("check_for_updates"),
  installUpdate: () => call("install_update"),
  cancelUpdate: () => call("cancel_update"),
  skipUpdate: () => call("skip_update"),
  dismissUpdate: () => call("dismiss_update"),
  openReleaseNotes: () => call("open_release_notes"),
  openProjectPage: () => call("open_project_page"),
};
