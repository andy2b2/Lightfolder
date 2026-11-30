const numberFormat = new Intl.NumberFormat();

/** 51204 becomes "51,204" (or the local equivalent). */
export function formatCount(count: number): string {
  return numberFormat.format(count);
}

/** "1 item", "2 items", "51,204 items". */
export function countOf(count: number, one: string, many: string): string {
  return `${formatCount(count)} ${count === 1 ? one : many}`;
}
