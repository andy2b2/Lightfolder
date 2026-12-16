import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { searchNames, type NameHit } from "./core";

interface Props {
  /** Hidden folders and files are included when this is on. */
  showHidden: boolean;
  /** Goes up when the library changes, so an open search is asked again. */
  revision: number;
  onPick: (hit: NameHit) => void;
}

/**
 * The top bar's search. One box finds folders and files by name and lists
 * the best matches, folders first. Choosing one is the parent's job.
 * Nothing here is remembered.
 */
export default function NameSearch({ showHidden, revision, onPick }: Props) {
  const [draft, setDraft] = useState("");
  const [hits, setHits] = useState<NameHit[]>([]);
  const [open, setOpen] = useState(false);
  const [settled, setSettled] = useState(false);
  const [active, setActive] = useState(0);
  const root = useRef<HTMLDivElement>(null);
  const listId = useId();

  useEffect(() => {
    const query = draft.trim();
    if (query === "") return;
    let stale = false;
    const handle = window.setTimeout(() => {
      searchNames(query, showHidden)
        .then((next) => {
          if (stale) return;
          setHits(next);
          setActive(0);
          setSettled(true);
        })
        .catch(() => {
          if (stale) return;
          setHits([]);
          setSettled(true);
        });
    }, 200);
    return () => {
      stale = true;
      window.clearTimeout(handle);
    };
  }, [draft, showHidden, revision]);

  useEffect(() => {
    if (!open) return;
    function onPointer(event: PointerEvent) {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    }
    document.addEventListener("pointerdown", onPointer);
    return () => document.removeEventListener("pointerdown", onPointer);
  }, [open]);

  function choose(hit: NameHit) {
    setDraft("");
    setHits([]);
    setOpen(false);
    onPick(hit);
  }

  function onKeyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key === "Escape") {
      if (!open) return;
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
      return;
    }
    if (!open || hits.length === 0) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive((current) => Math.min(current + 1, hits.length - 1));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive((current) => Math.max(current - 1, 0));
    } else if (event.key === "Enter") {
      event.preventDefault();
      const hit = hits[Math.min(active, hits.length - 1)];
      if (hit) choose(hit);
    }
  }

  const current = hits.length === 0 ? 0 : Math.min(active, hits.length - 1);
  const rows = hits.map((hit, index) => ({
    hit,
    index,
    heading:
      index === 0 || hits[index - 1].kind !== hit.kind
        ? hit.kind === "folder"
          ? "Folders"
          : "Files"
        : null,
  }));

  return (
    <div className="filter-pop name-search" ref={root}>
      <label className="toolbar-control">
        Search
        <input
          type="search"
          value={draft}
          spellCheck={false}
          autoComplete="off"
          autoCorrect="off"
          placeholder="Folder or file"
          aria-expanded={open}
          aria-controls={open && hits.length > 0 ? listId : undefined}
          aria-activedescendant={
            open && hits.length > 0 ? `${listId}-${current}` : undefined
          }
          aria-autocomplete="list"
          onChange={(event) => {
            const next = event.target.value;
            setDraft(next);
            // Drop the previous list at once, so Enter cannot open a result
            // for a query that is no longer in the box.
            setHits([]);
            setActive(0);
            setSettled(false);
            setOpen(next.trim() !== "");
          }}
          onKeyDown={onKeyDown}
          onFocus={() => {
            if (draft.trim() !== "") setOpen(true);
          }}
        />
      </label>
      {open && settled && hits.length === 0 && (
        <p className="search-panel search-empty">No matches</p>
      )}
      {open && hits.length > 0 && (
        <div className="search-panel" id={listId} role="listbox" aria-label="Search results">
          {rows.map(({ hit, index, heading }) => {
            const label = hit.place === "" ? hit.name : `${hit.name}, ${hit.place}`;
            return (
              <div key={`${hit.kind}-${hit.libraryFolderId}-${hit.relPath}-${hit.id}`}>
                {heading && <div className="search-heading">{heading}</div>}
                <button
                  type="button"
                  id={`${listId}-${index}`}
                  role="option"
                  className="search-hit"
                  aria-selected={index === current}
                  aria-label={label}
                  onMouseEnter={() => setActive(index)}
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => choose(hit)}
                >
                  <span className="search-name">{hit.name}</span>
                  {hit.place !== "" && <span className="search-place">{hit.place}</span>}
                </button>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
