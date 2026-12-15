import type { ReactNode } from "react";

/**
 * Drawings for the window chrome. They are original shapes, not pictures
 * taken from Picasa. Drawn, rather than typed as emoji, so a folder looks
 * the same on Windows and on a Mac.
 */
function Glyph({
  className,
  children,
}: {
  className?: string;
  children: ReactNode;
}) {
  return (
    <svg
      className={className === undefined ? "chrome-icon" : `chrome-icon ${className}`}
      viewBox="0 0 16 16"
      width="16"
      height="16"
      aria-hidden="true"
      focusable="false"
    >
      {children}
    </svg>
  );
}

/** A closed manila folder, for a folder in the list or a grid heading. */
export function FolderGlyph() {
  return (
    <Glyph className="folder-glyph">
      <path
        fill="#e4b84e"
        d="M1.2 4.35c0-.6.48-1.05 1.05-1.05H5.7c.28 0 .54.11.73.31l.62.66h6.7c.57 0 1.05.48 1.05 1.05v6.85c0 .57-.48 1.05-1.05 1.05H2.25c-.57 0-1.05-.48-1.05-1.05V4.35z"
      />
      <path
        fill="#f8e3a0"
        d="M1.45 6.15h13.1v5.85c0 .42-.34.75-.75.75H2.2c-.41 0-.75-.33-.75-.75V6.15z"
      />
      <path fill="#fff4cc" d="M1.45 6.15h13.1v1.05H1.45z" />
    </Glyph>
  );
}

/** A short stack of prints, for All photos. */
export function AlbumGlyph() {
  return (
    <Glyph className="album-glyph">
      <rect x="3.35" y="1.5" width="10.4" height="7.7" rx="0.7" fill="#d3dbe4" />
      <rect
        x="1.3"
        y="3.3"
        width="11.7"
        height="9.4"
        rx="0.85"
        fill="#f7f4ee"
        stroke="#c4b8a4"
        strokeWidth="0.75"
      />
      <circle cx="4.15" cy="6.15" r="0.95" fill="#e4b84e" />
      <path fill="#6f9ab8" d="M2.3 11.2 5.05 8.5l1.7 1.55 2.35-2.35 3.15 3.5z" />
    </Glyph>
  );
}

/**
 * The folder icon, and the small mark already used for a folder with new
 * or changed photos. The mark is only paint: the row's description says why.
 */
export function FolderMark({
  album = false,
  changed = false,
}: {
  album?: boolean;
  changed?: boolean;
}) {
  return (
    <span className="folder-mark">
      {album ? <AlbumGlyph /> : <FolderGlyph />}
      {changed ? <span className="folder-status" aria-hidden="true" /> : null}
    </span>
  );
}

/** Add folder: a manila folder and a plus. */
export function AddFolderGlyph() {
  return (
    <Glyph>
      <path
        fill="#e4b84e"
        d="M1.05 4.5c0-.55.45-1 1-1h3.05c.22 0 .43.09.58.24l.6.66h6.55c.55 0 1 .45 1 1v6.15c0 .55-.45 1-1 1H2.05c-.55 0-1-.45-1-1V4.5z"
      />
      <path
        fill="#f8e3a0"
        d="M1.25 6.2h13.5v5.7c0 .4-.32.72-.72.72H1.97c-.4 0-.72-.32-.72-.72V6.2z"
      />
      <path
        fill="#1f4e86"
        d="M10.05 7.25h1.2v1.55h1.6v1.2h-1.6v1.6h-1.2v-1.6H8.45v-1.2h1.6V7.25z"
      />
    </Glyph>
  );
}

/** Folder manager: two folders, one in front of the other. */
export function ManagerGlyph() {
  return (
    <Glyph>
      <path
        fill="#c9963c"
        d="M1 2.55h3.7c.18 0 .35.07.48.2l.42.46H8.3c.38 0 .68.3.68.68v.7H1.55c-.3 0-.55-.25-.55-.55V2.55z"
      />
      <path fill="#f0d48a" d="M1.05 4.45h7.55v3.85c0 .36-.3.65-.66.65H1.7c-.36 0-.65-.29-.65-.65V4.45z" />
      <path
        fill="#e4b84e"
        d="M5.15 6.2h8.55c.45 0 .8.36.8.8v5.2c0 .44-.35.8-.8.8H5.95c-.45 0-.8-.36-.8-.8V6.2z"
      />
      <path fill="#f8e3a0" d="M5.4 7.55h8.7v4.55c0 .28-.22.5-.5.5H5.9c-.28 0-.5-.22-.5-.5V7.55z" />
    </Glyph>
  );
}

/** A landscape, for the Photos filter. */
export function PhotoGlyph() {
  return (
    <Glyph>
      <rect
        x="1.35"
        y="2.7"
        width="13.3"
        height="10.6"
        rx="1.15"
        fill="#e8f0f6"
        stroke="#5d84a4"
        strokeWidth="0.9"
      />
      <circle cx="5.15" cy="6.15" r="1.25" fill="#e4b84e" />
      <path fill="#5d8fb3" d="M2.35 11.7 5.55 8.6l1.9 1.7 2.35-2.3 3.5 3.7z" />
    </Glyph>
  );
}

/** A frame with a play mark, for the Videos filter. */
export function VideoGlyph() {
  return (
    <Glyph>
      <rect x="1.3" y="3.15" width="13.4" height="9.7" rx="1.2" fill="#2c3e50" />
      <path fill="#fff" d="M6.45 5.55v4.9l4.15-2.45z" />
    </Glyph>
  );
}

/** A photo and a video together, for the All filter. */
export function AllGlyph() {
  return (
    <Glyph>
      <rect
        x="1.15"
        y="2.15"
        width="8.7"
        height="7"
        rx="0.8"
        fill="#e8f0f6"
        stroke="#5d84a4"
        strokeWidth="0.75"
      />
      <circle cx="3.35" cy="4.35" r="0.75" fill="#e4b84e" />
      <path fill="#5d8fb3" d="M1.7 7.7 3.7 5.85l1.2 1.05 1.5-1.45 2.1 2.25z" />
      <rect x="6.15" y="6.15" width="8.5" height="7.2" rx="0.9" fill="#2c3e50" />
      <path fill="#fff" d="M9.15 8.15v3.3l2.85-1.65z" />
    </Glyph>
  );
}

/** The same star the photos use, empty until Starred is on. */
export function StarGlyph({ filled }: { filled: boolean }) {
  return (
    <Glyph>
      <path
        fill={filled ? "#e2a400" : "none"}
        stroke="#c48a00"
        strokeWidth="1.15"
        strokeLinejoin="round"
        d="M8 2.15 9.65 5.9l4.15.4-3.15 2.7.95 4.05L8 11.15 4.4 13.05l.95-4.05L2.2 6.3l4.15-.4z"
      />
    </Glyph>
  );
}

/** Two cards, one overlapping the other, for Find duplicates. */
export function DuplicatesGlyph() {
  return (
    <Glyph>
      <rect
        x="1.15"
        y="3.55"
        width="8.3"
        height="8.3"
        rx="1"
        fill="#d7e6f5"
        stroke="#5d7fa3"
        strokeWidth="0.85"
      />
      <rect
        x="5.5"
        y="1.45"
        width="8.3"
        height="8.3"
        rx="1"
        fill="#f7fbff"
        stroke="#3d6f9c"
        strokeWidth="0.85"
      />
    </Glyph>
  );
}

/** A place mark, for Geotagged. */
export function GeotagGlyph() {
  return (
    <Glyph>
      <path
        fill="#c4453c"
        d="M8 1.35c2.35 0 4.2 1.8 4.2 4.05 0 2.85-2.55 5.35-4.2 8.25C6.35 10.75 3.8 8.25 3.8 5.4 3.8 3.15 5.65 1.35 8 1.35z"
      />
      <circle cx="8" cy="5.35" r="1.45" fill="#fff" />
    </Glyph>
  );
}

/** A short page of lines, for Properties. */
export function PropertiesGlyph() {
  return (
    <Glyph>
      <rect
        x="2.15"
        y="1.45"
        width="11.7"
        height="13.1"
        rx="1.15"
        fill="#eef3f8"
        stroke="#5c6f82"
        strokeWidth="0.95"
      />
      <path
        stroke="#5c6f82"
        strokeWidth="1.05"
        strokeLinecap="round"
        d="M4.5 5.15h7M4.5 8h7M4.5 10.85h4.5"
      />
    </Glyph>
  );
}

/** Up and down, beside the Sort label. */
export function SortGlyph() {
  return (
    <Glyph>
      <path
        fill="currentColor"
        d="M4.55 1.7h1.15v7.55l1.7-1.7.95.95L5.15 12.7 2.0 8.5l.95-.95 1.6 1.7V1.7zM11.45 14.3h-1.15V6.75L8.6 8.45l-.95-.95 3.2-3.25 3.2 3.25-.95.95-1.65-1.7V14.3z"
      />
    </Glyph>
  );
}

/** A calendar, for listing folders by date. */
export function CalendarGlyph() {
  return (
    <Glyph>
      <rect
        x="1.8"
        y="2.85"
        width="12.4"
        height="11"
        rx="1.1"
        fill="#fff"
        stroke="currentColor"
        strokeWidth="1.05"
      />
      <path
        stroke="currentColor"
        strokeWidth="1.05"
        strokeLinecap="round"
        d="M1.8 6.15h12.4M5.1 1.7v2.15M10.9 1.7v2.15"
      />
    </Glyph>
  );
}

/** Nested folders, for the tree listing. */
export function TreeGlyph() {
  return (
    <Glyph>
      <path
        fill="currentColor"
        d="M1.6 1.8h4.3v3.1H1.6zM8.7 6.15h5.1v3.1H8.7zM8.7 11.05h5.1v3.1H8.7z"
      />
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="1.05"
        strokeLinejoin="round"
        d="M3.75 4.9v3.35H8.7M3.75 8.25v4.35H8.7"
      />
    </Glyph>
  );
}
