/**
 * The small gold star on a starred photo. It is the same filled shape as ★,
 * drawn rather than typed, so it looks the same on Windows and on a Mac.
 */
export default function StarBadge({ className }: { className: string }) {
  return (
    <svg className={className} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 17.27 18.18 21l-1.64-7.03L22 9.24l-7.19-.61L12 2 9.19 8.63 2 9.24l5.46 4.73L5.82 21z" />
    </svg>
  );
}
