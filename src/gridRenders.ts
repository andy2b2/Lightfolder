/** How many times the grid has been drawn. Tests use this. */
let gridRenders = 0;

export function noteGridRender(): void {
  gridRenders += 1;
}

export function gridRenderCount(): number {
  return gridRenders;
}
