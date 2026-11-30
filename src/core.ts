// The complete list of things the UI can ask the core (the Rust half) to do.
// The UI never touches the disk itself; everything goes through this file.

import { invoke } from "@tauri-apps/api/core";

export interface AppInfo {
  name: string;
  version: string;
}

export function getAppInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}
