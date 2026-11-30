/**
 * Estimates how long background work will still take, for the line at the
 * bottom of the window: "about 12 minutes left".
 *
 * Three rules keep it honest and calm:
 * - Nothing is said until the work has been watched for a while, because a
 *   speed measured over the first moments is a wild guess.
 * - The speed is the average over the last minute or so, not the last
 *   second, because photos, videos and small pictures go at very different
 *   speeds.
 * - What is shown is rounded coarsely and changes only now and then.
 */

/** Nothing is said until the work has been watched this long. */
const WATCH_FIRST_MS = 8_000;
/** The speed is the average over this much of the recent past. */
const RECENT_MS = 60_000;
/** A measurement is kept this often at most. */
const SAMPLE_EVERY_MS = 1_000;
/** What is shown changes this often at most. */
const CHANGE_EVERY_MS = 5_000;

interface Sample {
  at: number;
  done: number;
}

export class TimeLeft {
  private samples: Sample[] = [];
  private shown: string | null = null;
  private shownAt = -Infinity;

  /**
   * Takes the latest count and gives the words to show, or `null` when
   * there is nothing worth saying yet. `now` is in milliseconds.
   */
  add(done: number, total: number, now: number = performance.now()) {
    const last = this.samples[this.samples.length - 1];
    if (done >= total || (last && done < last.done)) {
      // Finished, or a new batch of work has begun: start afresh.
      this.samples = done >= total ? [] : [{ at: now, done }];
      this.shown = null;
      this.shownAt = -Infinity;
      return null;
    }
    if (!last || now - last.at >= SAMPLE_EVERY_MS) {
      this.samples.push({ at: now, done });
    }
    // One measurement from before the recent past is kept, so the average
    // always spans the whole of it.
    while (this.samples.length > 2 && now - this.samples[1].at >= RECENT_MS) {
      this.samples.shift();
    }

    if (now - this.shownAt < CHANGE_EVERY_MS) return this.shown;
    const first = this.samples[0];
    const watched = now - first.at;
    const made = done - first.done;
    if (watched < WATCH_FIRST_MS || made <= 0) {
      // A stall leaves the last words standing rather than guessing.
      if (made <= 0 && watched >= RECENT_MS) this.shown = null;
      return this.shown;
    }
    this.shown = inWords(((total - done) * watched) / made);
    this.shownAt = now;
    return this.shown;
  }
}

/** "about 12 minutes left", rounded more coarsely the longer it is. */
export function inWords(ms: number): string {
  const minutes = ms / 60_000;
  if (minutes < 1) return "less than a minute left";
  if (minutes < 10) {
    const whole = Math.round(minutes);
    return `about ${whole} ${whole === 1 ? "minute" : "minutes"} left`;
  }
  if (minutes < 55) return `about ${Math.round(minutes / 5) * 5} minutes left`;
  const halves = Math.round(minutes / 30);
  if (halves === 2) return "about an hour left";
  const hours = Math.floor(halves / 2);
  return halves % 2 === 0
    ? `about ${hours} hours left`
    : `about ${hours}½ hours left`;
}
