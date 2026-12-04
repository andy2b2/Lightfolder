#!/usr/bin/env node
// Opens the real, built app and measures the grid from inside its window:
// how smoothly it scrolls, and how long opening a folder, changing the sort,
// and selecting everything take, and how soon thumbnails appear. Also
// checks the grid works at all: that the tiles on screen always cover the
// window and get their names.
//
//   node scripts/measure-grid.mjs <the lightfolder program> [--expect 50000]
//        [--screenshot grid.png] [--native-driver <path>] [--summary <file>]
//        [--expect-thumbnails] [--thumbnail-minutes 15]
//
// It waits for the whole library's thumbnails before timing the scrolling,
// for at most that many minutes. To time a first run, delete the thumbnail
// cache (thumbs.db in the app's cache folder) beforehand.
//
// The app is driven through WebDriver, the standard remote control for web
// pages, using Tauri's `tauri-driver`. This is known to work on Linux.
// There is no such driver for the Mac's web engine. On Windows it did not
// work when tried on GitHub's build machines: the app's web engine (WebView2
// 157) started without the option that makes it listen for the driver, both
// when the driver started the app and when the option was given by hand.
//
// Before running: build the app, install tauri-driver
// (`cargo install tauri-driver --locked`), and open the app once to add a
// folder. Close the app first; only one copy can run.

import { spawn } from "node:child_process";
import { appendFileSync, writeFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

const DRIVER = "http://127.0.0.1:4444";

// The folder list only draws the rows in view and a few either side, however
// many folders there are. More rows than this in the page means it does not.
const MOST_FOLDER_ROWS_DRAWN = 400;

function parseArguments(argv) {
  const options = {
    program: null,
    expect: null,
    screenshot: null,
    nativeDriver: null,
    summary: null,
    thumbnailMinutes: 15,
    expectThumbnails: false,
  };
  const names = {
    "--expect": "expect",
    "--thumbnail-minutes": "thumbnailMinutes",
    "--screenshot": "screenshot",
    "--native-driver": "nativeDriver",
    "--summary": "summary",
  };
  for (let index = 0; index < argv.length; index++) {
    const name = names[argv[index]];
    if (argv[index] === "--expect-thumbnails") options.expectThumbnails = true;
    else if (name) options[name] = argv[++index];
    else if (!options.program) options.program = argv[index];
    else throw new Error(`unexpected argument: ${argv[index]}`);
  }
  if (!options.program) throw new Error("say where the built lightfolder program is");
  if (options.expect !== null) options.expect = Number(options.expect);
  options.thumbnailMinutes = Number(options.thumbnailMinutes);
  return options;
}

async function webdriver(method, path, body) {
  const response = await fetch(`${DRIVER}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const answer = await response.json();
  if (!response.ok) {
    throw new Error(`${method} ${path} failed: ${JSON.stringify(answer.value)}`);
  }
  return answer.value;
}

// Everything below this line that is passed to `inWindow` runs inside the
// app's window, not in Node. Each function gets its arguments, then a
// `done` function to call with the result.

function describeWindow(done) {
  const grid = document.querySelector(".grid");
  done({
    engine: navigator.userAgent,
    // Empty while the window is still loading.
    status: document.querySelector(".status-bar")?.textContent ?? "",
    tiles: document.querySelectorAll(".tile").length,
    // "Loading" until the names arrive.
    firstTile: document.querySelector('.tile[data-index="0"]')?.getAttribute("aria-label") ?? "Loading",
    gridWidth: grid ? grid.clientWidth : 0,
    gridHeight: grid ? grid.clientHeight : 0,
    scrollHeight: grid ? grid.scrollHeight : 0,
    pixelRatio: window.devicePixelRatio,
  });
}

/** Scrolls at a steady speed and records how long each frame took. */
function scrollAndTime(pixelsPerSecond, milliseconds, done) {
  const grid = document.querySelector(".grid");
  const furthest = grid.scrollHeight - grid.clientHeight;
  const frames = [];
  let started;
  let last;
  function frame(now) {
    frames.push(now - last);
    last = now;
    const elapsed = now - started;
    if (elapsed >= milliseconds) {
      grid.scrollTop = 0;
      frames.sort((a, b) => a - b);
      done({
        frames: frames.length,
        perSecond: (frames.length * 1000) / elapsed,
        median: frames[frames.length >> 1],
        p95: frames[Math.floor(frames.length * 0.95)],
        longest: frames[frames.length - 1],
        slow: frames.filter((time) => time > 34).length,
        scrolled: Math.min(furthest, (elapsed / 1000) * pixelsPerSecond),
      });
      return;
    }
    grid.scrollTop = Math.min(furthest, (elapsed / 1000) * pixelsPerSecond);
    requestAnimationFrame(frame);
  }
  grid.scrollTop = 0;
  requestAnimationFrame((now) => {
    started = last = now;
    requestAnimationFrame(frame);
  });
}

/**
 * Scrolls the same way, and on every frame checks that tiles cover the
 * whole window: no blank band at the top or bottom.
 */
function scrollAndCheck(pixelsPerSecond, milliseconds, done) {
  const grid = document.querySelector(".grid");
  const furthest = grid.scrollHeight - grid.clientHeight;
  let started;
  let frames = 0;
  let uncovered = 0;
  function frame(now) {
    const area = grid.getBoundingClientRect();
    const tiles = grid.querySelectorAll(".tile");
    if (tiles.length === 0) {
      uncovered++;
    } else {
      const first = tiles[0].getBoundingClientRect();
      const last = tiles[tiles.length - 1].getBoundingClientRect();
      const atEnd = grid.scrollTop >= furthest - 1;
      // Up to 8 pixels of margin sit above the first row.
      if (first.top > area.top + 9 || (!atEnd && last.bottom < area.bottom)) uncovered++;
    }
    frames++;
    const elapsed = now - started;
    if (elapsed >= milliseconds) {
      grid.scrollTop = 0;
      done({ frames, uncovered });
      return;
    }
    grid.scrollTop = Math.min(furthest, (elapsed / 1000) * pixelsPerSecond);
    requestAnimationFrame(frame);
  }
  grid.scrollTop = 0;
  requestAnimationFrame((now) => {
    started = now;
    requestAnimationFrame(frame);
  });
}

/**
 * Jumps to places all over the view and times how long the names take, or
 * (`what` is "thumbnails") how long until every tile on screen shows its
 * thumbnail, or the mark that says it has none.
 */
function jumpAndTime(jumps, what, done) {
  const grid = document.querySelector(".grid");
  const furthest = grid.scrollHeight - grid.clientHeight;
  const times = [];
  let jump = 0;
  function next() {
    if (jump === jumps) {
      grid.scrollTop = 0;
      times.sort((a, b) => a - b);
      done({ jumps, median: times[times.length >> 1], longest: times[times.length - 1] });
      return;
    }
    jump++;
    // The same scattered places every run.
    grid.scrollTop = Math.floor((((jump * 7919) % 1000) / 1000) * furthest);
    const started = performance.now();
    function check() {
      const tiles = [...grid.querySelectorAll(".tile")];
      const area = grid.getBoundingClientRect();
      const onScreen = tiles.filter((tile) => {
        const box = tile.getBoundingClientRect();
        return box.bottom > area.top && box.top < area.bottom;
      });
      const named = onScreen.every((tile) => tile.getAttribute("aria-label") !== "Loading");
      const pictured = onScreen.every((tile) => {
        const state = tile.dataset.thumb;
        if (!state || state === "pending") return false;
        return state !== "ready" || tile.querySelector(".tile-picture.has-image") !== null;
      });
      if (onScreen.length > 0 && named && (what === "names" || pictured)) {
        times.push(performance.now() - started);
        requestAnimationFrame(next);
      } else if (performance.now() - started > 20000) {
        // Say what the tiles were showing, to help find out why.
        const showing = {};
        const waiting = [];
        for (const tile of onScreen) {
          if (!tile.dataset.thumb || tile.dataset.thumb === "pending") {
            waiting.push(`${tile.getAttribute("aria-label")} (item ${tile.id})`);
          }
          const state =
            tile.getAttribute("aria-label") === "Loading"
              ? "no name"
              : tile.dataset.thumb === "ready" && !tile.querySelector(".tile-picture.has-image")
                ? "ready, picture not loaded"
                : (tile.dataset.thumb ?? "no answer from the core");
          showing[state] = (showing[state] ?? 0) + 1;
        }
        const summary = Object.entries(showing)
          .map(([state, count]) => `${count} ${state}`)
          .join(", ");
        const names = waiting.length > 0 ? `; waiting for ${waiting.slice(0, 5).join(", ")}` : "";
        done({ error: `tiles had no ${what} 20 seconds after jump ${jump} (${summary}${names})` });
      } else {
        requestAnimationFrame(check);
      }
    }
    requestAnimationFrame(check);
  }
  next();
}

/** What the tiles in the window show, and how far the thumbnail work has got. */
function describeThumbnails(done) {
  const grid = document.querySelector(".grid");
  const area = grid.getBoundingClientRect();
  const onScreen = [...grid.querySelectorAll(".tile")].filter((tile) => {
    const box = tile.getBoundingClientRect();
    return box.bottom > area.top && box.top < area.bottom;
  });
  const count = (state) => onScreen.filter((tile) => tile.dataset.thumb === state).length;
  done({
    onScreen: onScreen.length,
    pictures: onScreen.filter((tile) => tile.querySelector(".tile-picture.has-image")).length,
    cloud: count("cloud"),
    failed: count("failed"),
    unsupported: count("unsupported"),
    work: document.querySelector(".status-bar")?.textContent.match(/Making thumbnails [\d,]+ of [\d,]+/)?.[0] ?? null,
  });
}

/**
 * Switches the folder list to "By date" or "Tree", and times how long until
 * the window has drawn it. Says how many rows the list then has, and how
 * many of them are in the page: only the rows in view should be.
 */
function timeFolderListing(label, done) {
  const list = document.querySelector(".folder-list");
  const button = [...list.querySelectorAll(".folder-listings button")].find(
    (candidate) => candidate.textContent === label,
  );
  if (!button) {
    done({ error: `the folder list has no "${label}" button` });
    return;
  }
  const started = performance.now();
  button.click();
  // The frame after the next one begins once the next one has been drawn.
  requestAnimationFrame(() =>
    requestAnimationFrame(() =>
      done({
        milliseconds: performance.now() - started,
        pressed: button.getAttribute("aria-pressed") === "true",
        rows: [...list.querySelectorAll(".folder-rows")].reduce(
          (rows, part) => rows + Number(part.dataset.rows),
          0,
        ),
        drawn: list.querySelectorAll(".folder-rows > li").length,
        groups: list.querySelectorAll("section").length,
        first: list.querySelector("li button.folder .folder-name")?.textContent ?? null,
      }),
    ),
  );
}

/**
 * Scrolls the folder list from top to bottom to find the folder with the
 * most items, and leaves the list scrolled to it. The list only draws the
 * rows in view, so this is the only way to read every row.
 */
function showBiggestFolder(done) {
  const scroller = document.querySelector(".sidebar");
  const count = (row) =>
    Number(row.querySelector(".folder-count").textContent.replaceAll(",", ""));
  const furthest = () => scroller.scrollHeight - scroller.clientHeight;
  let biggest = null;
  function look() {
    for (const row of scroller.querySelectorAll(".folder-rows button.folder")) {
      if (biggest === null || count(row) > biggest.items) {
        biggest = {
          items: count(row),
          name: row.querySelector(".folder-name").textContent,
          at: scroller.scrollTop,
        };
      }
    }
    if (scroller.scrollTop >= furthest() - 1) {
      if (biggest) scroller.scrollTop = biggest.at;
      requestAnimationFrame(() => requestAnimationFrame(() => done(biggest ?? { error: "the folder list is empty" })));
      return;
    }
    scroller.scrollTop = Math.min(furthest(), scroller.scrollTop + Math.max(100, scroller.clientHeight));
    requestAnimationFrame(() => requestAnimationFrame(look));
  }
  scroller.scrollTop = 0;
  requestAnimationFrame(() => requestAnimationFrame(look));
}

/**
 * Does one of the named things, then times how long until the window shows
 * the result: the status line or the very first item has changed, and the
 * tiles on screen have their names.
 */
function timeUntilShown(action, done) {
  const grid = () => document.querySelector(".grid");
  const status = () =>
    [...document.querySelectorAll(".status-bar span")]
      .map((part) => part.textContent)
      .filter((text) => text !== "")
      .join(", ");
  // The view's first item, which is only on screen at the very top. A new
  // sort order puts a different item there.
  const firstItem = () => grid()?.querySelector('.tile[data-index="0"]') ?? null;
  const firstItemId = () => firstItem()?.id ?? null;
  const press = (key, ctrlKey) =>
    grid().dispatchEvent(new KeyboardEvent("keydown", { key, ctrlKey, bubbles: true }));
  const chooseSort = (choice) => {
    const box = document.querySelector(".toolbar select");
    // React only notices a change made through the element's own setter.
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set.call(box, choice);
    box.dispatchEvent(new Event("change", { bubbles: true }));
  };
  const actions = {
    sortZtoA: { run: () => chooseSort("name-z-a"), changes: firstItemId },
    sortAtoZ: { run: () => chooseSort("name-a-z"), changes: firstItemId },
    sortNewest: { run: () => chooseSort("date-newest"), changes: firstItemId },
    sortOldest: { run: () => chooseSort("date-oldest"), changes: firstItemId },
    sortLargest: { run: () => chooseSort("size-largest"), changes: firstItemId },
    sortSmallest: { run: () => chooseSort("size-smallest"), changes: firstItemId },
    openBiggestFolder: {
      run: () => {
        // The rows in view, which `showBiggestFolder` has scrolled to.
        const rows = [...document.querySelectorAll(".folder-list li button.folder")];
        const count = (row) =>
          Number(row.querySelector(".folder-count").textContent.replaceAll(",", ""));
        rows.sort((a, b) => count(b) - count(a))[0].click();
      },
      // A folder click scrolls. It does not change how many items are shown.
      changes: () => `${grid()?.scrollTop ?? ""}`,
    },
    openAllPhotos: {
      run: () => document.querySelector(".folder.all-photos").click(),
      changes: () =>
        `${grid()?.scrollTop ?? ""}|${document.querySelector(".folder.all-photos")?.getAttribute("aria-current") ?? ""}`,
    },
    selectAll: {
      run: () => {
        grid().focus();
        press("a", true);
      },
      changes: status,
    },
    selectNothing: { run: () => press("Escape", false), changes: status },
  };

  const { run, changes } = actions[action];
  const allNamed = () => {
    const tiles = grid() ? [...grid().querySelectorAll(".tile")] : [];
    return tiles.length > 0 && tiles.every((tile) => tile.getAttribute("aria-label") !== "Loading");
  };

  // Anything still on its way from the step before must land first, or it
  // would be mistaken for the result of this one. The window counts as
  // settled once it is at the top, fully named, and unchanged for 10 frames.
  const waitingSince = performance.now();
  let settledAs = null;
  let settledFrames = 0;
  function settle() {
    const now = `${changes()} ${firstItemId()} ${status()}`;
    const ready = grid() && grid().scrollTop === 0 && firstItem() !== null && allNamed();
    settledFrames = ready && now === settledAs ? settledFrames + 1 : 0;
    settledAs = now;
    if (settledFrames >= 10) {
      start();
    } else if (performance.now() - waitingSince > 10000) {
      done({ error: `the window never settled before ${action}` });
    } else {
      if (grid() && grid().scrollTop !== 0) grid().scrollTop = 0;
      requestAnimationFrame(settle);
    }
  }

  function start() {
    const before = changes();
    const started = performance.now();
    run();
    function check() {
      if (allNamed() && changes() !== null && changes() !== before) {
        done({
          milliseconds: performance.now() - started,
          status: status(),
          firstTile: firstItem()?.getAttribute("aria-label") ?? null,
        });
      } else if (performance.now() - started > 10000) {
        done({ error: `the window did not show the result of ${action} within 10 seconds` });
      } else {
        requestAnimationFrame(check);
      }
    }
    requestAnimationFrame(check);
  }

  requestAnimationFrame(settle);
}

async function main() {
  const options = parseArguments(process.argv.slice(2));
  const lines = [];
  const say = (line) => {
    console.log(line);
    lines.push(line);
  };
  let failed = false;
  const fail = (line) => {
    say(`FAIL: ${line}`);
    failed = true;
  };

  const driverArguments = options.nativeDriver ? ["--native-driver", options.nativeDriver] : [];
  const driver = spawn("tauri-driver", driverArguments, { stdio: ["ignore", "pipe", "pipe"] });
  let driverOutput = "";
  for (const stream of [driver.stdout, driver.stderr]) {
    stream.on("data", (text) => {
      driverOutput = (driverOutput + text).slice(-20_000);
    });
  }
  let driverProblem = null;
  driver.on("error", (error) => {
    driverProblem = error;
  });
  let session = null;

  try {
    for (let attempt = 0; ; attempt++) {
      if (driverProblem) throw new Error(`tauri-driver could not start: ${driverProblem.message}`);
      try {
        await webdriver("GET", "/status");
        break;
      } catch (error) {
        if (attempt === 50) throw new Error(`tauri-driver did not answer: ${error.message}`);
        await sleep(200);
      }
    }

    let created;
    try {
      created = await webdriver("POST", "/session", {
        capabilities: {
          alwaysMatch: { browserName: "wry", "tauri:options": { application: options.program } },
        },
      });
    } catch (error) {
      if (driverOutput) console.error(`What the driver said:\n${driverOutput}`);
      throw new Error(`the app's window could not be reached. ${error.message.slice(0, 300)}`);
    }
    session = created.sessionId;
    await webdriver("POST", `/session/${session}/timeouts`, { script: 120_000 });

    const inWindow = (run, ...args) =>
      webdriver("POST", `/session/${session}/execute/async`, {
        script: `(${run}).apply(null, arguments)`,
        args,
      });
    const must = (result) => {
      if (result.error) throw new Error(result.error);
      return result;
    };

    // Wait for the library to load and the first tiles to appear.
    let seen;
    for (let attempt = 0; ; attempt++) {
      seen = await inWindow(describeWindow);
      if (seen.tiles > 0 && seen.firstTile !== "Loading") break;
      if (attempt === 100) {
        throw new Error(`no tiles appeared; the window says: ${seen.status || "nothing yet"}`);
      }
      await sleep(200);
    }
    const items = Number(seen.status.match(/([\d,]+) items/)?.[1].replaceAll(",", ""));
    say(`Web engine: ${seen.engine}`);
    say(
      `Grid: ${items.toLocaleString("en")} items in a ${seen.gridWidth} by ${seen.gridHeight} pixel area, ` +
        `${seen.tiles} tiles built, ${seen.scrollHeight.toLocaleString("en")} pixels to scroll`,
    );
    if (options.expect !== null && items !== options.expect) {
      fail(`the grid shows ${items} items, expected ${options.expect}.`);
    }
    if (seen.tiles > 400) fail(`${seen.tiles} tiles were built; only the ones on screen should be.`);

    // Thumbnails. First with the background work still going, as when a
    // folder has just been added: the tiles on screen must not wait for it.
    const early = await inWindow(describeThumbnails);
    const jumpedEarly = must(await inWindow(jumpAndTime, 20, "thumbnails"));
    say(
      `Thumbnails, jumping to 20 places ${early.work ? `during "${early.work}"` : "with every thumbnail already made"}: ` +
        `all shown in ${jumpedEarly.median.toFixed(0)} ms typically, ${jumpedEarly.longest.toFixed(0)} ms at worst ` +
        `(targets: under 1,000 ms not yet made, under 100 ms once made)`,
    );
    const waitStarted = Date.now();
    let thumbnails;
    for (;;) {
      thumbnails = await inWindow(describeThumbnails);
      if (thumbnails.work === null) break;
      if (Date.now() - waitStarted > options.thumbnailMinutes * 60_000) {
        fail(`thumbnails were still being made after ${options.thumbnailMinutes} minutes: ${thumbnails.work}`);
        break;
      }
      await sleep(500);
    }
    if (early.work) {
      say(`Thumbnails for the whole library finished ${((Date.now() - waitStarted) / 1000).toFixed(0)} s later`);
    }
    await sleep(500);
    thumbnails = await inWindow(describeThumbnails);
    say(
      `Tiles in the window: ${thumbnails.onScreen}, of which ${thumbnails.pictures} show a thumbnail, ` +
        `${thumbnails.cloud} a cloud, ${thumbnails.failed} could not be read, ` +
        `${thumbnails.unsupported} are left alone (their kind needs the video helper, which was not found)`,
    );
    if (options.expectThumbnails && thumbnails.pictures === 0) {
      fail("no tile in the window shows a thumbnail.");
    }

    say("Scrolling, with thumbnails (a frame at 60 per second lasts 16.7 ms):");
    const wholeViewIn10Seconds = Math.round((seen.scrollHeight - seen.gridHeight) / 10);
    const speeds = [
      ["Steady, 1,500 pixels per second", 1_500, 5_000],
      ["Fast, 10,000 pixels per second", 10_000, 5_000],
      ["Whole view, top to bottom in 10 seconds", wholeViewIn10Seconds, 10_000],
    ];
    for (const [name, speed, time] of speeds) {
      const timed = await inWindow(scrollAndTime, speed, time);
      say(
        `  ${name}: ${timed.perSecond.toFixed(1)} frames per second; ` +
          `typical frame ${timed.median.toFixed(1)} ms, 95% within ${timed.p95.toFixed(1)} ms, ` +
          `longest ${timed.longest.toFixed(1)} ms; ${timed.slow} of ${timed.frames} frames took over two frame times`,
      );
      const checked = await inWindow(scrollAndCheck, speed, Math.min(time, 5_000));
      if (checked.uncovered > 0) {
        fail(`${name}: ${checked.uncovered} of ${checked.frames} frames had a blank band with no tiles.`);
      }
    }

    const jumped = must(await inWindow(jumpAndTime, 20, "names"));
    say(
      `Jumping to 20 places: names shown in ${jumped.median.toFixed(0)} ms typically, ` +
        `${jumped.longest.toFixed(0)} ms at worst`,
    );
    const jumpedLate = must(await inWindow(jumpAndTime, 20, "thumbnails"));
    say(
      `Jumping to 20 places, every thumbnail already made: all shown in ${jumpedLate.median.toFixed(0)} ms typically, ` +
        `${jumpedLate.longest.toFixed(0)} ms at worst (target: under 100 ms)`,
    );

    say("Time until the window shows the result (target: under 200 ms):");
    const timings = [
      ["Sort by date taken, newest first", "sortNewest"],
      ["Sort by name, Z to A", "sortZtoA"],
      ["Sort by name, A to Z", "sortAtoZ"],
      ["Sort by size, largest first", "sortLargest"],
      ["Sort by size, smallest first", "sortSmallest"],
      ["Sort by date taken, oldest first", "sortOldest"],
      ["Open the biggest folder", "openBiggestFolder"],
      ["Open All photos", "openAllPhotos"],
      ["Select all", "selectAll"],
    ];
    const firstTiles = {};
    for (const [name, action] of timings) {
      if (action === "openBiggestFolder") must(await inWindow(showBiggestFolder));
      const shown = must(await inWindow(timeUntilShown, action));
      const status = shown.status.replace(/,? ?Version.*/, "").trim();
      firstTiles[action] = shown.firstTile;
      say(`  ${name}: ${shown.milliseconds.toFixed(0)} ms (${status}; first tile ${shown.firstTile})`);
      if (action === "selectAll" && !shown.status.includes(`${items.toLocaleString("en")} selected`)) {
        fail(`Select all did not select all ${items} items: ${shown.status}`);
      }
    }
    must(await inWindow(timeUntilShown, "selectNothing"));
    for (const [one, other] of [
      ["sortZtoA", "sortAtoZ"],
      ["sortNewest", "sortOldest"],
      ["sortLargest", "sortSmallest"],
    ]) {
      if (items > 1 && firstTiles[one] === firstTiles[other]) {
        fail(`${one} and ${other} both start with ${firstTiles[one]}; sorting did not change the order shown.`);
      }
    }
    // The app opens sorted by date taken, oldest first.
    if (firstTiles.sortOldest !== seen.firstTile) {
      fail(`sorting by date, oldest first, again starts with ${firstTiles.sortOldest}, not ${seen.firstTile} as at the start.`);
    }

    for (const label of ["Tree", "By date"]) {
      const listed = must(await inWindow(timeFolderListing, label));
      say(
        `  List folders as “${label}”: ${listed.milliseconds.toFixed(0)} ms ` +
          `(${listed.rows.toLocaleString("en")} rows in ${listed.groups} groups, ` +
          `${listed.drawn} of them drawn; first ${listed.first})`,
      );
      if (!listed.pressed) fail(`The folder list did not switch to “${label}”.`);
      if (listed.rows === 0 || listed.drawn === 0) fail(`Listed as “${label}”, the folder list is empty.`);
      if (listed.drawn > MOST_FOLDER_ROWS_DRAWN) {
        fail(
          `Listed as “${label}”, ${listed.drawn} rows of folders are in the page; only the rows in view ` +
            `should be, at most ${MOST_FOLDER_ROWS_DRAWN}.`,
        );
      }
    }

    if (options.screenshot) {
      const picture = await webdriver("GET", `/session/${session}/screenshot`);
      writeFileSync(options.screenshot, Buffer.from(picture, "base64"));
      say(`Saved a picture of the window to ${options.screenshot}`);
    }
    if (!failed) say("PASS: the grid works; the timings above are measurements, not pass marks.");
  } catch (error) {
    fail(error.message);
  } finally {
    if (session) await webdriver("DELETE", `/session/${session}`).catch(() => {});
    driver.kill();
    if (options.summary) appendFileSync(options.summary, `${lines.join("\n")}\n`);
  }
  process.exitCode = failed ? 1 : 0;
}

main().catch((error) => {
  console.error(`FAIL: ${error.message}`);
  process.exitCode = 1;
});
