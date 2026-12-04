/**
 * A short PIN that must be entered before a hidden folder is shown again.
 * It is kept on this computer only, as a salted hash in the index settings,
 * never in a photo folder and never as the PIN itself.
 *
 * This is a simple lock against unhiding by accident or in passing. Anyone
 * who can read the index file can remove the hash. It is not a password
 * for the photos.
 */

export const HIDE_PIN_SETTING = "hidePin";

export interface StoredPin {
  salt: string;
  hash: string;
}

/** Four to eight digits, the whole of what was typed. */
export function pinIsAcceptable(pin: string): boolean {
  return /^[0-9]{4,8}$/.test(pin);
}

function hex(bytes: Uint8Array): string {
  return [...bytes].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

export function newSalt(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return hex(bytes);
}

export async function hashPin(pin: string, salt: string): Promise<string> {
  const data = new TextEncoder().encode(`${salt}:${pin}`);
  const digest = await crypto.subtle.digest("SHA-256", data);
  return hex(new Uint8Array(digest));
}

/** What was remembered, or `null` when nothing usable is there. */
export function readStoredPin(value: string | undefined): StoredPin | null {
  if (typeof value !== "string" || value === "") return null;
  try {
    const parsed = JSON.parse(value) as { salt?: unknown; hash?: unknown };
    if (
      typeof parsed.salt === "string" &&
      typeof parsed.hash === "string" &&
      parsed.salt !== "" &&
      parsed.hash !== ""
    ) {
      return { salt: parsed.salt, hash: parsed.hash };
    }
  } catch {
    return null;
  }
  return null;
}

/** Whether `pin` is the one that was stored. A mismatch takes the same path. */
export async function pinMatches(pin: string, stored: StoredPin): Promise<boolean> {
  const hash = await hashPin(pin, stored.salt);
  if (hash.length !== stored.hash.length) return false;
  let differ = 0;
  for (let index = 0; index < hash.length; index++) {
    differ |= hash.charCodeAt(index) ^ stored.hash.charCodeAt(index);
  }
  return differ === 0;
}
