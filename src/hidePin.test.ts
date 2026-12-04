import { expect, test } from "vitest";
import { hashPin, newSalt, pinIsAcceptable, pinMatches, readStoredPin } from "./hidePin";

test("a PIN is four to eight digits", () => {
  expect(pinIsAcceptable("1234")).toBe(true);
  expect(pinIsAcceptable("12345678")).toBe(true);
  expect(pinIsAcceptable("123")).toBe(false);
  expect(pinIsAcceptable("123456789")).toBe(false);
  expect(pinIsAcceptable("12ab")).toBe(false);
  expect(pinIsAcceptable("")).toBe(false);
});

test("the same PIN matches, and a different one does not, and the PIN itself is not stored", async () => {
  const salt = newSalt();
  const hash = await hashPin("2468", salt);
  expect(hash).not.toContain("2468");
  const stored = { salt, hash };
  expect(await pinMatches("2468", stored)).toBe(true);
  expect(await pinMatches("2469", stored)).toBe(false);
  expect(readStoredPin(JSON.stringify(stored))).toEqual(stored);
  expect(readStoredPin(undefined)).toBeNull();
  expect(readStoredPin("not json")).toBeNull();
});
