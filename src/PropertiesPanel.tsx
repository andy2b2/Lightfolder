import type { ReactNode } from "react";
import type { ItemProperties } from "./core";
import {
  countOf,
  formatBytes,
  formatCoordinates,
  formatDateTime,
  formatDuration,
  formatExposureTime,
  formatFNumber,
  formatFocalLength,
} from "./format";
import type { Selection } from "./selection";
import { useItemProperties } from "./useDetails";

interface Props {
  selection: Selection;
  /** Changes when files have been read, so the details are fetched again. */
  detailsVersion: number;
}

/** What the date shown is, in the panel's words. */
const DATE_LABELS = {
  taken: "Date taken",
  recorded: "Date recorded",
  modified: "Date modified",
} as const;

/**
 * The panel on the right: what is known about the selected photo or video
 * (v1 plan, section 15).
 */
export default function PropertiesPanel({ selection, detailsVersion }: Props) {
  const selected = selection.ids.size;
  const only = selected === 1 ? [...selection.ids][0] : null;
  const properties = useItemProperties(only, detailsVersion);

  return (
    <aside className="properties" aria-label="Properties">
      <h2>Properties</h2>
      {selected === 0 ? (
        <p className="properties-hint">
          Select a photo or video to see its details.
        </p>
      ) : selected > 1 ? (
        <p className="properties-hint">
          {countOf(selected, "item", "items")} selected. Select one to see its
          details.
        </p>
      ) : properties ? (
        <Details properties={properties} />
      ) : null}
    </aside>
  );
}

function Details({ properties }: { properties: ItemProperties }) {
  const {
    details,
    kind,
    dateSource,
    width,
    height,
    durationMs,
    camera,
    lens,
    latitude,
    longitude,
  } = properties;
  const exposure = exposureOf(properties);
  const nothingFromTheCamera =
    camera === null && lens === null && exposure === null;

  return (
    <>
      <p className="properties-name">{properties.name}</p>
      {details === "cloud" && (
        <p className="properties-note" role="note">
          This file is online only. Lightfolder never downloads files by itself,
          so what is inside it (the date taken, the camera, the size of the
          picture) will show once the file is on this computer.
        </p>
      )}
      {details === "unreadable" && (
        <p className="properties-note" role="note">
          The file could not be opened just now, so what is inside it is not
          shown.
        </p>
      )}
      <dl>
        <Row label="Folder">{properties.folder}</Row>
        <Row label="Size">{formatBytes(properties.size)}</Row>
        {width !== null && height !== null && (
          <Row label="Dimensions">
            {width} × {height}
          </Row>
        )}
        {durationMs !== null && (
          <Row label="Length">{formatDuration(durationMs)}</Row>
        )}
        <Row label={DATE_LABELS[dateSource]}>
          {formatDateTime(properties.dateMs)}
          {dateSource === "modified" && details === "read" && (
            <span className="properties-aside">
              {kind === "video"
                ? "The file holds no recording date, so it is sorted by when it was last changed."
                : "The file holds no date taken, so it is sorted by when it was last changed."}
            </span>
          )}
        </Row>
        {camera !== null && <Row label="Camera">{camera}</Row>}
        {lens !== null && <Row label="Lens">{lens}</Row>}
        {exposure !== null && <Row label="Exposure">{exposure}</Row>}
        {latitude !== null && longitude !== null && (
          <Row label="GPS">{formatCoordinates(latitude, longitude)}</Row>
        )}
      </dl>
      {details === "read" && kind === "photo" && nothingFromTheCamera && (
        <p className="properties-hint">The file holds no camera details.</p>
      )}
    </>
  );
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="properties-row">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

/** The exposure settings on one line: "1/250 s · f/2.8 · ISO 100 · 50 mm". */
function exposureOf(properties: ItemProperties): string | null {
  const { exposureSeconds, fNumber, iso, focalLengthMm } = properties;
  const parts = [
    exposureSeconds !== null ? formatExposureTime(exposureSeconds) : null,
    fNumber !== null ? formatFNumber(fNumber) : null,
    iso !== null ? `ISO ${iso}` : null,
    focalLengthMm !== null ? formatFocalLength(focalLengthMm) : null,
  ].filter((part) => part !== null);
  return parts.length > 0 ? parts.join("  ·  ") : null;
}
