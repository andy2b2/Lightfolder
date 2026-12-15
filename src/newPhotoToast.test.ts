import { expect, test } from "vitest";
import type { NewPhotos } from "./core";
import { foldToast } from "./newPhotoToast";

function arrival(over: Partial<NewPhotos> & Pick<NewPhotos, "id" | "name">): NewPhotos {
  return {
    label: "Lisbon",
    folderKey: "1/2019/Lisbon",
    folderId: 12,
    count: 1,
    ...over,
  };
}

test("the first arrival is the toast", () => {
  const next = foldToast(null, arrival({ id: 4, name: "one.jpg", count: 3 }));
  expect(next).toEqual(arrival({ id: 4, name: "one.jpg", count: 3 }));
});

test("a burst in one folder keeps that folder and adds the counts", () => {
  const first = foldToast(null, arrival({ id: 1, name: "a.jpg" }));
  const next = foldToast(first, arrival({ id: 2, name: "b.jpg", count: 4 }));
  expect(next.label).toBe("Lisbon");
  expect(next.name).toBe("b.jpg");
  expect(next.count).toBe(5);
  expect(next.folderKey).toBe("1/2019/Lisbon");
});

test("files from two folders become Recents and keep the latest name", () => {
  const first = foldToast(null, arrival({ id: 1, name: "a.jpg" }));
  const next = foldToast(
    first,
    arrival({
      id: 9,
      name: "c.jpg",
      label: "Skiing",
      folderKey: "1/2018/Skiing",
      folderId: 11,
      count: 2,
    }),
  );
  expect(next.label).toBe("Recents");
  expect(next.folderKey).toBe("");
  expect(next.name).toBe("c.jpg");
  expect(next.count).toBe(3);
  expect(next.folderId).toBe(11);
});

test("a batch the core already called Recents stays Recents", () => {
  const first = foldToast(null, arrival({ id: 1, name: "a.jpg" }));
  const next = foldToast(
    first,
    arrival({ id: 2, name: "b.jpg", label: "Recents", folderKey: "", count: 6 }),
  );
  expect(next.label).toBe("Recents");
  expect(next.count).toBe(7);
});

test("dismissing starts the count again", () => {
  const next = foldToast(null, arrival({ id: 8, name: "later.jpg" }));
  expect(next.count).toBe(1);
  expect(next.name).toBe("later.jpg");
});
