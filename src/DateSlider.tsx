/** The date range of the open view, as two handles on one slider. */

const DAY_MS = 86_400_000;
const HOUR_MS = 3_600_000;

export default function DateSlider({
  earliest,
  latest,
  from,
  to,
  onChange,
}: {
  earliest: number;
  latest: number;
  from: number;
  to: number;
  onChange: (next: { from: number; to: number }) => void;
}) {
  const span = Math.max(latest - earliest, 1);
  const step = span > 2 * DAY_MS ? DAY_MS : span > 2 * HOUR_MS ? HOUR_MS : 60_000;
  const label = (ms: number) =>
    new Date(ms).toLocaleDateString(undefined, {
      year: "numeric",
      month: "short",
      day: "numeric",
    });
  return (
    <div className="date-slider" role="group" aria-label="Date range">
      <input
        type="range"
        aria-label="From"
        aria-valuetext={label(from)}
        min={earliest}
        max={latest}
        step={step}
        value={from}
        onChange={(event) => {
          const next = Number(event.target.value);
          onChange({ from: Math.min(next, to), to });
        }}
      />
      <input
        type="range"
        aria-label="Until"
        aria-valuetext={label(to)}
        min={earliest}
        max={latest}
        step={step}
        value={to}
        onChange={(event) => {
          const next = Number(event.target.value);
          onChange({ from, to: Math.max(next, from) });
        }}
      />
    </div>
  );
}
