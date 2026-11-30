import { useEffect, useRef, useState } from "react";
import { openWebPage, type AppInfo, type WebPage } from "./core";
import lgpl from "./licences/LGPL-2.1.txt?raw";

/** The version of FFmpeg that `scripts/ffmpeg/build.sh` builds. */
export const FFMPEG_VERSION = "9.1";

interface AboutDialogProps {
  appInfo: AppInfo | null;
  onClose: () => void;
}

/**
 * Says which version of Lightfolder this is, and gives the notice that
 * FFmpeg's licence asks for: that FFmpeg is included, under which licence,
 * and where its source code is.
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
        <h2 id="about-title">About Lightfolder</h2>
        <p>
          {appInfo ? `Version ${appInfo.version}. ` : ""}A lightweight photo
          and video folder viewer.
        </p>

        <h3>FFmpeg</h3>
        <p>
          Video thumbnails are made by FFmpeg {FFMPEG_VERSION}, which is
          installed with Lightfolder as a separate program
          (lightfolder-ffmpeg). FFmpeg is free software from the FFmpeg
          project, licensed under the GNU Lesser General Public License (LGPL),
          version 2.1 or later. Lightfolder uses it unchanged, and you may
          replace that program with your own build of FFmpeg.
        </p>
        <p>
          FFmpeg’s source code: {link("ffmpegSource", `https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VERSION}.tar.xz`)}
        </p>
        <p>
          The copy here leaves out most of FFmpeg, keeping what is needed to
          read one frame of a video. The script that builds it, and lists
          what is kept, is scripts/ffmpeg/build.sh in Lightfolder’s own
          code: {link("lightfolderCode", "https://github.com/andy2b2/Lightfolder")}
        </p>
        <details>
          <summary>The licence (LGPL 2.1) in full</summary>
          <pre className="licence" tabIndex={0}>
            {lgpl}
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
