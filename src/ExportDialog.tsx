import { useEffect, useRef, useState } from "react";
import {
  exportPhotos,
  livePhotoFrame,
  livePhotosForExport,
  type FrameChoice,
  type LivePhotoExport,
} from "./core";

interface ExportDialogProps {
  ids: number[];
  onCancel: () => void;
  onDone: (sentence: string) => void;
}

interface ShownFrame {
  state: "loading" | "ok" | "failed" | "cloud";
  jpeg: string | null;
}

/**
 * Asks for a size and a quality, then for a folder. A Live Photo movie
 * in the selection shows its frames so one can be chosen. Nothing is
 * written until the folder is chosen. The originals are only read, and
 * a file that is online only is not opened.
 */
export default function ExportDialog({ ids, onCancel, onDone }: ExportDialogProps) {
  const [side, setSide] = useState("1600");
  const [quality, setQuality] = useState("90");
  const [busy, setBusy] = useState(false);
  const [photos, setPhotos] = useState<LivePhotoExport[] | null>(null);
  const [atMs, setAtMs] = useState<Record<number, number>>({});
  const [learned, setLearned] = useState<Record<number, number>>({});
  const [cloud, setCloud] = useState<Record<number, boolean>>({});
  const [shown, setShown] = useState<Record<number, ShownFrame>>({});
  const got = useRef<Record<number, number>>({});

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") onCancel();
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onCancel]);

  useEffect(() => {
    let cancelled = false;
    livePhotosForExport(ids)
      .then((list) => {
        if (!cancelled) setPhotos(list);
      })
      .catch(() => {
        if (!cancelled) setPhotos([]);
      });
    return () => {
      cancelled = true;
    };
  }, [ids]);

  useEffect(() => {
    if (!photos) return;
    let cancelled = false;
    const wanted = photos
      .filter((photo) => !photo.offline && !cloud[photo.id])
      .map((photo) => ({
        photo,
        at: Math.min(atMs[photo.id] ?? 0, spanOf(photo, learned)),
      }))
      .filter((item) => got.current[item.photo.id] !== item.at);
    const handle = window.setTimeout(() => {
      void (async () => {
        for (const item of wanted) {
          if (cancelled) return;
          setShown((current) => {
            if (current[item.photo.id]?.jpeg) return current;
            return { ...current, [item.photo.id]: { state: "loading", jpeg: null } };
          });
          try {
            const frame = await livePhotoFrame(item.photo.id, item.at);
            if (cancelled) return;
            if (frame.state === "cloud") {
              got.current[item.photo.id] = item.at;
              setCloud((current) =>
                current[item.photo.id] ? current : { ...current, [item.photo.id]: true },
              );
              setShown((current) => ({ ...current, [item.photo.id]: { state: "cloud", jpeg: null } }));
              continue;
            }
            if (frame.state === "ok" && frame.jpeg) {
              got.current[item.photo.id] = item.at;
              setShown((current) => ({
                ...current,
                [item.photo.id]: { state: "ok", jpeg: frame.jpeg },
              }));
              if (frame.durationMs && frame.durationMs > 0) {
                const duration = frame.durationMs;
                setLearned((current) =>
                  current[item.photo.id] === duration
                    ? current
                    : { ...current, [item.photo.id]: duration },
                );
                setAtMs((current) => {
                  const value = current[item.photo.id] ?? 0;
                  const next = Math.min(value, duration, item.photo.maxMs);
                  return next === value ? current : { ...current, [item.photo.id]: next };
                });
              }
              continue;
            }
            setShown((current) => ({
              ...current,
              [item.photo.id]: { state: "failed", jpeg: current[item.photo.id]?.jpeg ?? null },
            }));
          } catch {
            if (!cancelled) {
              setShown((current) => ({
                ...current,
                [item.photo.id]: { state: "failed", jpeg: current[item.photo.id]?.jpeg ?? null },
              }));
            }
          }
        }
      })();
    }, 160);
    return () => {
      cancelled = true;
      window.clearTimeout(handle);
    };
  }, [photos, atMs, learned, cloud]);

  async function onSubmit(event: React.FormEvent) {
    event.preventDefault();
    if (busy) return;
    const longest = Number(side);
    const level = Number(quality);
    if (!Number.isInteger(longest) || longest < 16 || longest > 3840) return;
    if (!Number.isInteger(level) || level < 1 || level > 100) return;
    setBusy(true);
    const frames: FrameChoice[] = (photos ?? [])
      .filter((photo) => !photo.offline && !cloud[photo.id])
      .map((photo) => ({
        id: photo.id,
        atMs: Math.min(atMs[photo.id] ?? 0, spanOf(photo, learned)),
      }));
    try {
      const done = await exportPhotos(ids, longest, level, frames);
      if (done.outcome === "cancelled") onCancel();
      else onDone(done.sentence);
    } catch (error) {
      onDone(String(error));
    }
  }

  const listed = photos ?? [];
  const choosing = listed.length > 0;

  return (
    <div className="dialog-backdrop">
      <form
        className={choosing ? "dialog export-frames" : "dialog"}
        role="dialog"
        aria-modal="true"
        aria-labelledby="export-title"
        onSubmit={onSubmit}
      >
        <h2 id="export-title">Export copies?</h2>
        <p>
          Smaller JPEG copies will be written into a folder you pick. An ordinary video is
          skipped.{" "}
          {choosing
            ? "A Live Photo movie is saved as a JPEG of the frame you choose below. It starts on the opening frame."
            : "A Live Photo movie, or another short .mov, is saved as a JPEG of its opening frame."}{" "}
          {listed.some((photo) => photo.paired) &&
            "When its still photo is selected as well, that frame is the copy that is saved. "}
          A name already there is left as it is. The originals are not changed.
        </p>
        {choosing && (
          <div className="live-frames" aria-label="Live Photo frames">
            {listed.map((photo) => (
              <LiveFrameRow
                key={photo.id}
                photo={photo}
                cloud={photo.offline || cloud[photo.id] === true}
                at={Math.min(atMs[photo.id] ?? 0, spanOf(photo, learned))}
                max={spanOf(photo, learned)}
                shown={shown[photo.id]}
                onChange={(value) => setAtMs((current) => ({ ...current, [photo.id]: value }))}
              />
            ))}
          </div>
        )}
        <label className="toolbar-control">
          Longest side
          <input aria-label="Longest side" value={side} onChange={(event) => setSide(event.target.value)} />
        </label>
        <label className="toolbar-control">
          Quality
          <input aria-label="Quality" value={quality} onChange={(event) => setQuality(event.target.value)} />
        </label>
        <p>Nothing is written until you choose the folder.</p>
        <div className="dialog-buttons">
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={busy}>
            Export
          </button>
        </div>
      </form>
    </div>
  );
}

function spanOf(photo: LivePhotoExport, learned: Record<number, number>): number {
  const cap = photo.maxMs > 0 ? photo.maxMs : 8000;
  const known = learned[photo.id];
  if (known && known > 0) return Math.min(known, cap);
  return cap;
}

function frameMoment(ms: number): string {
  if (ms <= 0) return "Opening frame";
  const seconds = ms / 1000;
  const shown = seconds >= 10 ? String(Math.round(seconds)) : seconds.toFixed(1);
  return `${shown} seconds in`;
}

function LiveFrameRow({
  photo,
  cloud,
  at,
  max,
  shown,
  onChange,
}: {
  photo: LivePhotoExport;
  cloud: boolean;
  at: number;
  max: number;
  shown: ShownFrame | undefined;
  onChange: (value: number) => void;
}) {
  const title = photo.paired ? "Live Photo" : "Short movie";
  if (cloud) {
    return (
      <div className="live-frame">
        <p className="live-frame-name">
          {title} · {photo.name}
        </p>
        <p>
          {photo.name} is online only. It will not be downloaded, and no frame is chosen.
        </p>
      </div>
    );
  }
  return (
    <div className="live-frame">
      <p className="live-frame-name">
        {title} · {photo.name}
      </p>
      {shown?.jpeg ? (
        <img alt="" src={`data:image/jpeg;base64,${shown.jpeg}`} />
      ) : (
        <p>{shown?.state === "failed" ? "That frame could not be read." : "Reading the frame…"}</p>
      )}
      <input
        type="range"
        aria-label={`Frame of ${photo.name}`}
        aria-valuetext={frameMoment(at)}
        min={0}
        max={max}
        step={50}
        value={at}
        onChange={(event) => onChange(Number(event.target.value))}
      />
      <p className="live-frame-time">{frameMoment(at)}</p>
    </div>
  );
}
