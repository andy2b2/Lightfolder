import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen } from "@testing-library/react";
import { expect, test } from "vitest";
import App from "./App";

test("shows the app name and the version reported by the core", async () => {
  const commands: string[] = [];
  mockIPC((command) => {
    commands.push(command);
    return { name: "Lightfolder", version: "9.8.7" };
  });

  render(<App />);

  expect(
    screen.getByRole("heading", { name: "Lightfolder" }),
  ).toBeInTheDocument();
  expect(await screen.findByText("Version 9.8.7")).toBeInTheDocument();
  expect(commands).toEqual(["app_info"]);
});

test("still shows the window when the core cannot be reached", async () => {
  mockIPC(() => {
    throw new Error("core unavailable");
  });

  render(<App />);

  expect(
    screen.getByRole("heading", { name: "Lightfolder" }),
  ).toBeInTheDocument();
  await Promise.resolve();
  expect(screen.queryByText(/^Version/)).not.toBeInTheDocument();
});
