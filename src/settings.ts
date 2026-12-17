import { useEffect, useState } from "react";
import { getSettings, rememberSetting } from "./core";
import { readSeenFolders, type SeenFolders } from "./folderSeen";

/**
 * How the window was left the last time, to open the same way. Anything
 * not remembered, or remembered in a form this version does not
 * understand, is `null` and the usual starting value is used.
 */
export interface Settings {
  /** The thumbnail size the slider was left at, in pixels. */
  tileSize: number | null;
  /** The choice in the Sort box, by its key. */
  sort: string | null;
  /** How the folder list was laid out. */
  folderList: "date" | "tree" | null;
  /** The folders of the tree that were closed, by their keys. */
  closedFolders: string[];
  /** Whether the Properties panel was showing. */
  propertiesShown: boolean | null;
  /** Hidden photos and folders stay in the view, dimmed. */
  showHidden: boolean;
  /** Photos, videos, or both. Absent means both. */
  media: "all" | "photos" | "videos" | null;
  /** Only starred items. */
  starredOnly: boolean;
  /** Only items with a place. */
  geotaggedOnly: boolean;
  /**
   * The count and newest modified time of each folder the last time it was
   * accepted. `null` until the library has been noted once.
   */
  seenFolders: SeenFolders | null;
  /** How many background jobs may run at once. `null` until chosen. */
  workProcessors: number | null;
  /** How much memory one picture may use, in megabytes. `null` until chosen. */
  workMemoryMb: number | null;
  /** Background work ignores the processor and memory caps. */
  workUnlimited: boolean;
}

export const NOTHING_REMEMBERED: Settings = {
  tileSize: null,
  sort: null,
  folderList: null,
  closedFolders: [],
  propertiesShown: null,
  showHidden: false,
  media: null,
  starredOnly: false,
  geotaggedOnly: false,
  seenFolders: null,
  workProcessors: null,
  workMemoryMb: null,
  workUnlimited: false,
};

/** A change is written this long after the last one, not on every step. */
const SAVE_AFTER_MS = 400;

/** Makes sense of what the core kept, ignoring anything unexpected. */
export function readSettings(saved: Record<string, string>): Settings {
  const read = (name: keyof Settings): unknown => {
    const text = saved[name];
    if (typeof text !== "string") return undefined;
    try {
      return JSON.parse(text) as unknown;
    } catch {
      return undefined;
    }
  };
  const tileSize = read("tileSize");
  const sort = read("sort");
  const folderList = read("folderList");
  const closedFolders = read("closedFolders");
  const propertiesShown = read("propertiesShown");
  const showHidden = read("showHidden");
  const media = read("media");
  const starredOnly = read("starredOnly");
  const geotaggedOnly = read("geotaggedOnly");
  const seenFolders = read("seenFolders");
  const workProcessors = read("workProcessors");
  const workMemoryMb = read("workMemoryMb");
  const workUnlimited = read("workUnlimited");
  return {
    tileSize:
      typeof tileSize === "number" && Number.isFinite(tileSize)
        ? tileSize
        : null,
    sort: typeof sort === "string" ? sort : null,
    folderList:
      folderList === "date" || folderList === "tree" ? folderList : null,
    closedFolders: Array.isArray(closedFolders)
      ? closedFolders.filter((key): key is string => typeof key === "string")
      : [],
    propertiesShown:
      typeof propertiesShown === "boolean" ? propertiesShown : null,
    showHidden: showHidden === true,
    media: media === "photos" || media === "videos" || media === "all" ? media : null,
    starredOnly: starredOnly === true,
    geotaggedOnly: geotaggedOnly === true,
    seenFolders: readSeenFolders(seenFolders),
    workProcessors: readCount(workProcessors),
    workMemoryMb: readCount(workMemoryMb),
    workUnlimited: workUnlimited === true,
  };
}

/** A whole number the sliders can be set to, or nothing if it is not one. */
function readCount(value: unknown): number | null {
  return typeof value === "number" && Number.isInteger(value) && value > 0
    ? value
    : null;
}

const waiting = new Map<keyof Settings, ReturnType<typeof setTimeout>>();
const unsaved = new Map<keyof Settings, unknown>();

function save(name: keyof Settings) {
  const timer = waiting.get(name);
  if (timer !== undefined) clearTimeout(timer);
  waiting.delete(name);
  if (!unsaved.has(name)) return;
  const value = unsaved.get(name);
  unsaved.delete(name);
  // A setting that could not be saved is not worth a message: the window
  // simply opens the usual way next time.
  try {
    rememberSetting(name, JSON.stringify(value)).catch(() => {});
  } catch {
    // The core is unreachable when the UI runs in a plain web browser.
  }
}

/**
 * Remembers one setting for next time. Written a moment after the last
 * change, so dragging the size slider is one write, not fifty.
 */
export function remember<Name extends keyof Settings>(
  name: Name,
  value: NonNullable<Settings[Name]>,
) {
  unsaved.set(name, value);
  const timer = waiting.get(name);
  if (timer !== undefined) clearTimeout(timer);
  waiting.set(
    name,
    setTimeout(() => save(name), SAVE_AFTER_MS),
  );
}

/** Writes at once whatever is still waiting, as when the window closes. */
export function saveSettingsNow() {
  for (const name of [...unsaved.keys()]) save(name);
}

/** Drops whatever is still waiting without writing it. For tests. */
export function forgetUnsavedSettings() {
  for (const timer of waiting.values()) clearTimeout(timer);
  waiting.clear();
  unsaved.clear();
}

/**
 * What was remembered from last time, or `null` while it is being fetched.
 * If it cannot be fetched, the window opens the usual way.
 */
export function useSavedSettings(): Settings | null {
  const [settings, setSettings] = useState<Settings | null>(null);

  useEffect(() => {
    let cancelled = false;
    getSettings()
      .then(readSettings, () => NOTHING_REMEMBERED)
      .then((saved) => {
        if (!cancelled) setSettings(saved);
      });
    // Closing the window straight after a change must not lose it.
    window.addEventListener("pagehide", saveSettingsNow);
    return () => {
      cancelled = true;
      window.removeEventListener("pagehide", saveSettingsNow);
    };
  }, []);

  return settings;
}
