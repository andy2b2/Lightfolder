import { describe, expect, it } from "vitest";
import { inWords, TimeLeft } from "./timeLeft";

/** Feeds a steady `perSecond` for `seconds`, once a second, from `start`. */
function steady(
  timeLeft: TimeLeft,
  total: number,
  perSecond: number,
  seconds: number,
  start = { at: 0, done: 0 },
) {
  let said: string | null = null;
  for (let second = 1; second <= seconds; second++) {
    start.at += 1_000;
    start.done += perSecond;
    said = timeLeft.add(start.done, total, start.at);
  }
  return said;
}

describe("the words for the time left", () => {
  it("round more coarsely the longer it is", () => {
    expect(inWords(20_000)).toBe("less than a minute left");
    expect(inWords(80_000)).toBe("about 1 minute left");
    expect(inWords(4.4 * 60_000)).toBe("about 4 minutes left");
    expect(inWords(12 * 60_000)).toBe("about 10 minutes left");
    expect(inWords(13 * 60_000)).toBe("about 15 minutes left");
    expect(inWords(52 * 60_000)).toBe("about 50 minutes left");
    expect(inWords(58 * 60_000)).toBe("about an hour left");
    expect(inWords(95 * 60_000)).toBe("about 1½ hours left");
    expect(inWords(125 * 60_000)).toBe("about 2 hours left");
    expect(inWords(260 * 60_000)).toBe("about 4½ hours left");
  });
});

describe("the estimate of the time left", () => {
  it("says nothing in the first moments", () => {
    const timeLeft = new TimeLeft();
    expect(timeLeft.add(0, 60_000, 0)).toBeNull();
    // A burst in the first seconds would be a wild guess.
    expect(timeLeft.add(5_000, 60_000, 1_000)).toBeNull();
    expect(timeLeft.add(5_100, 60_000, 7_000)).toBeNull();
  });

  it("goes by the speed once it has been watched for a while", () => {
    const timeLeft = new TimeLeft();
    timeLeft.add(0, 60_000, 0);
    // 100 a second: 60,000 take ten minutes.
    expect(steady(timeLeft, 60_000, 100, 10)).toBe("about 10 minutes left");
  });

  it("does not jump about when the speed wobbles from second to second", () => {
    const timeLeft = new TimeLeft();
    timeLeft.add(0, 600_000, 0);
    const state = { at: 0, done: 0 };
    steady(timeLeft, 600_000, 100, 60, state);
    const said = new Set<string | null>();
    for (let second = 0; second < 60; second++) {
      state.at += 1_000;
      // Fast and slow seconds in turn, 100 a second on average.
      state.done += second % 2 === 0 ? 180 : 20;
      said.add(timeLeft.add(state.done, 600_000, state.at));
    }
    expect([...said]).toEqual(["about 1½ hours left"]);
  });

  it("changes what it says only now and then", () => {
    const timeLeft = new TimeLeft();
    timeLeft.add(0, 100_000, 0);
    const state = { at: 0, done: 0 };
    steady(timeLeft, 100_000, 100, 20, state);
    let changes = 0;
    let before = timeLeft.add(state.done, 100_000, state.at);
    for (let second = 0; second < 30; second++) {
      state.at += 1_000;
      state.done += 100;
      const now = timeLeft.add(state.done, 100_000, state.at);
      if (now !== before) changes += 1;
      before = now;
    }
    // Thirty seconds allow six changes at most, however fast it counts.
    expect(changes).toBeLessThanOrEqual(6);
  });

  it("follows a lasting change of speed", () => {
    const timeLeft = new TimeLeft();
    timeLeft.add(0, 1_000_000, 0);
    const state = { at: 0, done: 0 };
    // Small pictures first, then large photos at a tenth of the speed.
    steady(timeLeft, 1_000_000, 1_000, 30, state);
    const said = steady(timeLeft, 1_000_000, 100, 120, state);
    // 958,000 left at 100 a second is about 160 minutes.
    expect(said).toBe("about 2½ hours left");
  });

  it("starts afresh when the work finishes and when new work begins", () => {
    const timeLeft = new TimeLeft();
    timeLeft.add(0, 60_000, 0);
    const state = { at: 0, done: 0 };
    expect(steady(timeLeft, 60_000, 100, 10, state)).not.toBeNull();
    expect(timeLeft.add(60_000, 60_000, 20_000)).toBeNull();
    // A new folder is added: the count starts again, and so does the wait.
    expect(timeLeft.add(10, 5_000, 21_000)).toBeNull();
    expect(timeLeft.add(500, 5_000, 26_000)).toBeNull();
    expect(timeLeft.add(1_000, 5_000, 31_000)).toBe("less than a minute left");
  });

  it("says nothing while nothing has been made", () => {
    const timeLeft = new TimeLeft();
    timeLeft.add(100, 60_000, 0);
    expect(timeLeft.add(100, 60_000, 30_000)).toBeNull();
  });

  it("stops guessing when the work has stood still for a minute", () => {
    const timeLeft = new TimeLeft();
    timeLeft.add(0, 60_000, 0);
    const state = { at: 0, done: 0 };
    expect(steady(timeLeft, 60_000, 100, 10, state)).not.toBeNull();
    expect(steady(timeLeft, 60_000, 0, 200, state)).toBeNull();
  });
});
