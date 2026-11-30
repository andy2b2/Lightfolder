#!/usr/bin/env node
// Opens the real, built app and measures the grid from inside its window:
// how smoothly it scrolls, and how long opening a folder, changing the sort,
// and selecting everything take. Also checks the grid works at all: that
// the tiles on screen always cover the window and get their names.
//
//   node scripts/measure-grid.mjs <the lightfolder program> [--expect 50000]
//        [--screenshot grid.png] [--native-driver <path>] [--summary <file>]
//
//   node scripts/measure-grid.mjs --attach 127.0.0.1:9222 --native-driver
//        <path to msedgedriver.exe> [the other options]
//
// The app is driven through WebDriver, the standard remote control for web
// pages. There are drivers for the web engines Windows and Linux use; there
// is none for the Mac's.
//
// The first form starts the app itself, through Tauri's `tauri-driver`.
// Before running: build the app, install tauri-driver
// (`cargo install tauri-driver --locked`), and open the app once to add a
// folder. Close the app first; only one copy can run.
//
// The second form, for Windows, joins an app that is already open and was
// started with the environment variable
// WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222.

import { execFile, spawn } from "node:child_process";
import { appendFileSync, writeFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

const DRIVER = "http://127.0.0.1:4444";

function parseArguments(argv) {
  const options = {
    program: null,
    attach: null,
    expect: null,
    screenshot: null,
    nativeDriver: null,
    summary: null,
  };
  const names = {
    "--attach": "attach",
    "--expect": "expect",
    "--screenshot": "screenshot",
    "--native-driver": "nativeDriver",
    "--summary": "summary",
  };
  for (let index = 0; index < argv.length; index++) {
    const name = names[argv[index]];
    if (name) options[name] = argv[++index];
    else if (!options.program) options.program = argv[index];
    else throw new Error(`unexpected argument: ${argv[index]}`);
  }
  if (options.attach) {
    if (!options.nativeDriver) throw new Error("--attach needs --native-driver");
  } else if (!options.program) {
    throw new Error("say where the built lightfolder program is");
  }
  if (options.expect !== null) options.expect = Number(options.expect);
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

/** Jumps to places all over the view and times how long the names take. */
function jumpAndTime(jumps, done) {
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
      if (onScreen.length > 0 && named) {
        times.push(performance.now() - started);
        requestAnimationFrame(next);
      } else if (performance.now() - started > 5000) {
        done({ error: `tiles had no names 5 seconds after jump ${jump}` });
      } else {
        requestAnimationFrame(check);
      }
    }
    requestAnimationFrame(check);
  }
  next();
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
    sortZtoA: { run: () => chooseSort("1"), changes: firstItemId },
    sortAtoZ: { run: () => chooseSort("0"), changes: firstItemId },
    openBiggestFolder: {
      run: () => {
        const rows = [...document.querySelectorAll(".folder-list li button")];
        const count = (row) =>
          Number(row.querySelector(".folder-count").textContent.replaceAll(",", ""));
        rows.sort((a, b) => count(b) - count(a))[0].click();
      },
      changes: status,
    },
    openAllPhotos: {
      run: () => document.querySelector(".folder.all-photos").click(),
      changes: status,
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

/**
 * On Windows, lists the app's processes and its web engine's, with the
 * options each was started with. Used to explain a window that never
 * answered: was the app running, and was its web engine told to listen?
 */
function describeProcesses() {
  if (process.platform !== "win32") return Promise.resolve("");
  const command =
    "Get-CimInstance Win32_Process -Filter \"Name='lightfolder.exe' OR Name='msedgewebview2.exe'\" | " +
    "ForEach-Object { \"$($_.ProcessId) (started by $($_.ParentProcessId)): $($_.CommandLine)\" }";
  return new Promise((resolve) => {
    execFile("powershell", ["-NoProfile", "-Command", command], (error, output) => {
      resolve(error ? `could not list processes: ${error.message}` : output.trim() || "none");
    });
  });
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

  // Joining an open app needs no tauri-driver: the engine's own driver does it.
  const [driverProgram, driverArguments, capabilities] = options.attach
    ? [
        options.nativeDriver,
        ["--port=4444"],
        { browserName: "webview2", "ms:edgeOptions": { debuggerAddress: options.attach } },
      ]
    : [
        "tauri-driver",
        options.nativeDriver ? ["--native-driver", options.nativeDriver] : [],
        { browserName: "wry", "tauri:options": { application: options.program } },
      ];
  const driver = spawn(driverProgram, driverArguments, { stdio: ["ignore", "pipe", "pipe"] });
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
      if (driverProblem) throw new Error(`${driverProgram} could not start: ${driverProblem.message}`);
      try {
        await webdriver("GET", "/status");
        break;
      } catch (error) {
        if (attempt === 50) throw new Error(`${driverProgram} did not answer: ${error.message}`);
        await sleep(200);
      }
    }

    // If the window has not answered after 20 seconds, note what is running
    // while it still is; the driver closes the app when it gives up.
    let running = null;
    const slow = setTimeout(() => {
      running = describeProcesses();
    }, 20_000);
    let created;
    try {
      created = await webdriver("POST", "/session", { capabilities: { alwaysMatch: capabilities } });
    } catch (error) {
      const processes = await running;
      if (processes) console.error(`Running 20 seconds after the app was started:\n${processes}`);
      if (driverOutput) console.error(`What the driver said:\n${driverOutput}`);
      throw new Error(`the app's window could not be reached. ${error.message.slice(0, 300)}`);
    } finally {
      clearTimeout(slow);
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

    say("Scrolling (a frame at 60 per second lasts 16.7 ms):");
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

    const jumped = must(await inWindow(jumpAndTime, 20));
    say(
      `Jumping to 20 places: names shown in ${jumped.median.toFixed(0)} ms typically, ` +
        `${jumped.longest.toFixed(0)} ms at worst`,
    );

    say("Time until the window shows the result (target: under 200 ms):");
    const timings = [
      ["Sort, Z to A", "sortZtoA"],
      ["Sort, A to Z", "sortAtoZ"],
      ["Open the biggest folder", "openBiggestFolder"],
      ["Open All photos", "openAllPhotos"],
      ["Select all", "selectAll"],
    ];
    const firstTiles = {};
    for (const [name, action] of timings) {
      const shown = must(await inWindow(timeUntilShown, action));
      const status = shown.status.replace(/,? ?Version.*/, "").trim();
      firstTiles[action] = shown.firstTile;
      say(`  ${name}: ${shown.milliseconds.toFixed(0)} ms (${status}; first tile ${shown.firstTile})`);
      if (action === "selectAll" && !shown.status.includes(`${items.toLocaleString("en")} selected`)) {
        fail(`Select all did not select all ${items} items: ${shown.status}`);
      }
    }
    must(await inWindow(timeUntilShown, "selectNothing"));
    if (items > 1 && firstTiles.sortZtoA === firstTiles.sortAtoZ) {
      fail(`both sort orders start with ${firstTiles.sortAtoZ}; sorting did not change the order shown.`);
    }
    if (firstTiles.sortAtoZ !== seen.firstTile) {
      fail(`sorting A to Z again starts with ${firstTiles.sortAtoZ}, not ${seen.firstTile} as at the start.`);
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
