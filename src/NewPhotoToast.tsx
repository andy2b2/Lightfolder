import { useEffect, useState } from "react";
import {
  onThumbnailsChanged,
  thumbnailUrl,
  toastThumbnail,
  type ThumbInfo,
} from "./core";
import type { PhotoToast } from "./newPhotoToast";

/**
 * The small picture in the toast. Asks once. An online-only file comes
 * back as a cloud, and the file is not opened. A later "thumbnails-changed"
 * fills the picture in when it is made.
 */
function useToastPicture(id: number | null): ThumbInfo | null {
  const [info, setInfo] = useState<ThumbInfo | null>(null);
  useEffect(() => {
    if (id === null) return;
    let stopped = false;
    const keep = (next: ThumbInfo) => {
      if (stopped || next.id !== id) return;
      setInfo((current) =>
        current !== null && current.id === id && current.seq > next.seq ? current : next,
      );
    };
    toastThumbnail(id).then(keep).catch(() => {});
    const stop = onThumbnailsChanged((tiles) => {
      for (const tile of tiles) keep(tile);
    });
    return () => {
      stopped = true;
      stop();
    };
  }, [id]);
  if (info === null || info.id !== id) return null;
  return info;
}

/**
 * Picasa's new-photo card: folder or Recents, the file's name, a thumbnail,
 * and a close button. Sits just above the status bar.
 */
export default function NewPhotoToast({
  toast,
  onDismiss,
}: {
  toast: PhotoToast;
  onDismiss: () => void;
}) {
  const picture = useToastPicture(toast.id);
  const ready =
    picture !== null && (picture.state === "ready" || picture.state === "readyCloud");
  const cloud = picture?.state === "cloud" || picture?.state === "readyCloud";
  const described =
    toast.count > 1
      ? `${toast.count.toLocaleString("en-US")} new in ${toast.label}. Latest: ${toast.name}`
      : `New in ${toast.label}: ${toast.name}`;

  return (
    <div className="new-photo-toast" role="status" aria-label={described}>
      <PhotosIcon />
      <div className="new-photo-toast-text">
        <div className="new-photo-toast-label">
          <span className="new-photo-toast-folder">{toast.label}</span>
          {toast.count > 1 && (
            <span className="new-photo-toast-count">
              {toast.count.toLocaleString("en-US")} new
            </span>
          )}
        </div>
        <div className="new-photo-toast-name" title={toast.name}>
          {toast.name}
        </div>
      </div>
      <div className="new-photo-toast-thumb" aria-hidden="true">
        {ready && picture !== null ? (
          <img src={thumbnailUrl(toast.id, picture.version)} alt="" />
        ) : null}
        {cloud && (
          <svg className="new-photo-toast-cloud" viewBox="0 0 24 24">
            <path d="M7 18.5h10a4 4 0 0 0 .6-7.96 5.5 5.5 0 0 0-10.6-1.3A4.75 4.75 0 0 0 7 18.5Z" />
          </svg>
        )}
      </div>
      <button
        type="button"
        className="new-photo-toast-dismiss"
        aria-label="Dismiss"
        title="Dismiss"
        onClick={onDismiss}
      >
        ×
      </button>
    </div>
  );
}

/** A small stack of pictures, in the place Picasa put its folder icon. */
function PhotosIcon() {
  return (
    <svg className="new-photo-toast-icon" viewBox="0 0 32 32" aria-hidden="true">
      <rect x="4" y="8" width="18" height="14" rx="1.5" fill="#7eb0d4" />
      <rect x="8" y="6" width="18" height="14" rx="1.5" fill="#f0c419" />
      <rect x="11" y="9" width="17" height="15" rx="1.5" fill="#5aaa6a" />
      <circle cx="16" cy="14" r="2" fill="#f4f7f2" />
      <path d="M12 22.5 16.5 17l3 3.2 2-1.7 4.5 4" fill="none" stroke="#f4f7f2" strokeWidth="1.4" />
    </svg>
  );
}
