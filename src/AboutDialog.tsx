import { useEffect, useRef, useState } from "react";
import iconUrl from "../src-tauri/icons/source.svg?url";
import { openWebPage, type AppInfo, type WebPage } from "./core";
import apache from "./licences/Apache-2.0.txt?raw";
import cc0 from "./licences/CC0-1.0.txt?raw";
import copyrights from "./licences/copyrights.txt?raw";
import dav1dLicence from "./licences/dav1d-BSD-2-Clause.txt?raw";
import lgpl from "./licences/LGPL-2.1.txt?raw";
import mit from "./licences/MIT.txt?raw";
import sqliteBlessing from "./licences/sqlite-blessing.txt?raw";
import zlibLicence from "./licences/zlib.txt?raw";

/** The version of FFmpeg that `scripts/ffmpeg/build.sh` builds. */
export const FFMPEG_VERSION = "9.1";
/** The version of dav1d that the same script builds into it. */
export const DAV1D_VERSION = "1.5.5";

interface AboutDialogProps {
  appInfo: AppInfo | null;
  onClose: () => void;
}

/**
 * Says which version of Lightfolder this is, and gives the notices the
 * open-source pieces ask for. FFmpeg's licence asks that the app say
 * FFmpeg is included, under which licence, and where its source code is.
 * The same for dav1d, which is built into that copy of FFmpeg. The other
 * building blocks are named here too, with the wording of their licences.
 */
export default function AboutDialog({ appInfo, onClose }: AboutDialogProps) {
  const closeButton = useRef<HTMLButtonElement>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    closeButton.current?.focus();
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") onClose();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  function link(page: WebPage, address: string) {
    return (
      <button
        type="button"
        className="link"
        onClick={() => {
          setProblem(null);
          openWebPage(page).catch(() =>
            setProblem(`The page could not be opened. Its address is ${address}`),
          );
        }}
      >
        {address}
      </button>
    );
  }

  return (
    <div className="dialog-backdrop">
      <div
        className="dialog about"
        role="dialog"
        aria-modal="true"
        aria-labelledby="about-title"
      >
        <div className="about-heading">
          <img className="about-mark" src={iconUrl} alt="" width={48} height={48} />
          <h2 id="about-title">About Lightfolder</h2>
        </div>
        <p>
          {appInfo ? `Version ${appInfo.version}. ` : ""}A lightweight photo
          and video folder viewer.
        </p>

        <h3>FFmpeg</h3>
        <p>
          The thumbnails of videos, of iPhone photos (HEIC) and of a few
          less common kinds of picture are made by FFmpeg {FFMPEG_VERSION},
          which is installed with Lightfolder as a separate program
          (lightfolder-ffmpeg). FFmpeg is free software from the FFmpeg
          project, licensed under the GNU Lesser General Public License (LGPL),
          version 2.1 or later. Lightfolder uses it unchanged, and you may
          replace that program with your own build of FFmpeg.
        </p>
        <p>
          FFmpeg’s source code: {link("ffmpegSource", `https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VERSION}.tar.xz`)}
        </p>
        <p>
          The copy here keeps what is needed to read one frame of a video,
          or one picture, of any kind FFmpeg knows, and leaves out the rest:
          sound, writing video, the network, and opening files by name. The script that
          builds it, and says what is kept, is scripts/ffmpeg/build.sh in
          Lightfolder’s own
          code: {link("lightfolderCode", "https://github.com/andy2b2/Lightfolder")}
        </p>
        <details>
          <summary>The licence (LGPL 2.1) in full</summary>
          <pre className="licence" tabIndex={0}>
            {lgpl}
          </pre>
        </details>

        <h3>dav1d</h3>
        <p>
          The newest kind of web video (AV1) is opened by dav1d{" "}
          {DAV1D_VERSION}, from VideoLAN and the dav1d authors, which is built
          into that same program. Its source code is at
          https://downloads.videolan.org/pub/videolan/dav1d/{DAV1D_VERSION}/
        </p>
        <details>
          <summary>dav1d’s licence in full</summary>
          <pre className="licence" tabIndex={0}>
            {dav1dLicence}
          </pre>
        </details>

        <h3>The other building blocks</h3>
        <p>
          The rest of Lightfolder is open source too, and Lightfolder does
          not change it. The window is Tauri. The layout of the window is
          React. The index is SQLite, brought in by rusqlite. Pictures are
          read by separate libraries: ordinary pictures, JPEG XL, SVG
          drawings (resvg), the first page of a PDF (hayro), and the camera
          details (nom-exif). Folder watching, and the cleaning up of
          Windows paths, are given to the public domain under CC0. zlib is
          linked into the video helper, so that helper can read a video
          stored with that compression.
        </p>
        <p>
          Those pieces are under the MIT licence, the Apache Licence 2.0,
          or CC0, except SQLite, which is in the public domain, and zlib,
          which has the notice below. Where a library offers a choice of
          MIT or Apache 2.0, both wordings are here.
        </p>
        <details>
          <summary>Copyright lines, and the MIT licence in full</summary>
          <pre className="licence" tabIndex={0}>
            {copyrights}
            {"\n"}
            {mit}
          </pre>
        </details>
        <details>
          <summary>The Apache Licence 2.0 in full</summary>
          <pre className="licence" tabIndex={0}>
            {apache}
          </pre>
        </details>
        <details>
          <summary>CC0 1.0 in full</summary>
          <pre className="licence" tabIndex={0}>
            {cc0}
          </pre>
        </details>
        <details>
          <summary>SQLite’s blessing</summary>
          <pre className="licence" tabIndex={0}>
            {sqliteBlessing}
          </pre>
        </details>
        <details>
          <summary>zlib’s notice in full</summary>
          <pre className="licence" tabIndex={0}>
            {zlibLicence}
          </pre>
        </details>

        {problem && (
          <p className="dialog-path" role="status">
            {problem}
          </p>
        )}
        <div className="dialog-buttons">
          <button type="button" ref={closeButton} onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
