import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, test } from "vitest";
import App from "./App";
import type { Library } from "./core";
import { callsTo, fakeCore } from "./testing/fakeCore";

/** A date in the given year, for the folder list to group by. */
const during = (year: number) => Date.UTC(year, 2, 12, 14);

/**
 * Pictures holds a folder that only contains another folder (Art), plus
 * folders whose names the search should keep apart (Artwork, Skiing, Img).
 */
const library: Library = {
  totalItems: 5,
  libraryFolders: [
    {
      id: 1,
      path: "C:\\Users\\me\\Pictures",
      name: "Pictures",
      itemCount: 5,
      scan: { state: "done" },
      folders: [
        { id: 21, relPath: "Art/Sketches", itemCount: 1, dateMs: during(2019) },
        { id: 22, relPath: "Artwork", itemCount: 1, dateMs: during(2020) },
        { id: 23, relPath: "Skiing", itemCount: 2, dateMs: during(2018) },
        { id: 24, relPath: "Img", itemCount: 1, dateMs: during(2017) },
      ],
    },
  ],
};

async function open() {
  const core = fakeCore(library);
  render(<App />);
  await screen.findByRole("listbox", { name: "Photos and videos" });
  return core;
}

function searchBox() {
  return screen.getByRole("searchbox", { name: "Search" });
}

function typeSearch(value: string) {
  fireEvent.change(searchBox(), { target: { value } });
}

test("typing a word lists matching folders, and choosing one jumps there", async () => {
  const core = await open();

  typeSearch("art");

  const results = await screen.findByRole("listbox", { name: "Search results" });
  const options = within(results).getAllByRole("option").map((option) => option.textContent);
  expect(options[0]).toContain("Art");
  expect(options.some((text) => text?.includes("Artwork"))).toBe(true);
  expect(options.some((text) => text?.includes("Skiing"))).toBe(false);
  expect(within(results).getByText("Folders")).toBeInTheDocument();

  fireEvent.click(within(results).getByRole("option", { name: /^Art,/ }));

  // Art only holds Sketches, so the list switches to Tree for this session.
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "Tree" })).toHaveAttribute("aria-pressed", "true"),
  );
  expect(screen.getByRole("button", { name: "Art" })).toHaveAttribute("aria-expanded", "true");
  expect(screen.getByRole("button", { name: /^Sketches/ })).toHaveAttribute("aria-current", "true");
  expect(
    callsTo(core, "remember_setting").some(
      ([, args]) => (args as { name: string }).name === "folderList",
    ),
  ).toBe(false);
  const asked = callsTo(core, "get_continuous_items").at(-1)![1] as {
    filter: { filename: string };
  };
  expect(asked.filter.filename).toBe("");
});

test("a folder the date list already shows stays on By date", async () => {
  await open();

  typeSearch("artwork");
  const results = await screen.findByRole("listbox", { name: "Search results" });
  fireEvent.keyDown(searchBox(), { key: "Enter" });

  await waitFor(() =>
    expect(screen.getByRole("button", { name: /^Artwork/ })).toHaveAttribute(
      "aria-current",
      "true",
    ),
  );
  expect(screen.getByRole("button", { name: "By date" })).toHaveAttribute("aria-pressed", "true");
  expect(results).not.toBeInTheDocument();
});

test("a file name opens that file in the window and does not hide the library", async () => {
  const core = await open();

  typeSearch("img");
  const results = await screen.findByRole("listbox", { name: "Search results" });
  const headings = within(results).getAllByText(/^(Folders|Files)$/).map((node) => node.textContent);
  expect(headings).toEqual(["Folders", "Files"]);

  fireEvent.click(
    within(results).getByRole("option", { name: "IMG_0001.jpg, Pictures / Artwork" }),
  );

  expect(await screen.findByRole("dialog", { name: "IMG_0001.jpg" })).toBeInTheDocument();
  expect(callsTo(core, "open_original")).toHaveLength(0);
  expect(screen.getByRole("button", { name: /^Artwork/ })).toHaveAttribute("aria-current", "true");
  const asked = callsTo(core, "get_continuous_items").at(-1)![1] as {
    filter: { filename: string };
  };
  expect(asked.filter.filename).toBe("");
});

test("a word that matches nothing says so, and Escape closes the list", async () => {
  await open();

  typeSearch("zzzz");
  expect(await screen.findByText("No matches")).toBeInTheDocument();

  fireEvent.keyDown(searchBox(), { key: "Escape" });
  expect(screen.queryByText("No matches")).toBeNull();
  expect(searchBox()).toHaveAttribute("aria-expanded", "false");
});

test("choosing a result clears a filter that would hide it, for this session only", async () => {
  const core = await open();

  fireEvent.click(screen.getByRole("button", { name: "Starred" }));
  await waitFor(() => expect(screen.getByRole("heading", { name: "Nothing matches" })).toBeInTheDocument());

  typeSearch("artwork");
  fireEvent.click(await screen.findByRole("option", { name: /^Artwork,/ }));

  await waitFor(() =>
    expect(screen.getByRole("button", { name: /^Artwork/ })).toHaveAttribute(
      "aria-current",
      "true",
    ),
  );
  expect(screen.getByRole("button", { name: "Starred" })).toHaveAttribute("aria-pressed", "false");
  expect(
    callsTo(core, "remember_setting").some(
      ([, args]) => (args as { name: string }).name === "starredOnly",
    ),
  ).toBe(false);
});
