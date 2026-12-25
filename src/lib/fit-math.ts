/**
 * Shrink each rendered equation that is wider than its line until it fits,
 * down to `MIN_SCALE` of its size; past that it scrolls sideways as before.
 * KaTeX lays an equation out as one unbreakable box, so a long row such as
 * `E(10,−1,−6)  F(7,−2,7)  G(10,2,9)` otherwise overflows a narrow card.
 *
 * A short one in a sentence, `Σx = 28 130`, goes to the next line whole: KaTeX
 * lets it break after a sign.
 */
const MIN_SCALE = 0.6;
/** The part of its line up to which an equation is kept whole. */
const WHOLE = 0.5;
/** The signs of a formula that a table's cell keeps on one line: "C=O". */
const SHORT = 14;
const FITTED = "data-fitted";

export function fitWideMath(root: HTMLElement): void {
  const equations = [...root.querySelectorAll<HTMLElement>(".katex")];
  // Undo earlier fits first (all writes), then measure (all reads), then fit
  for (const k of equations) {
    if (k.hasAttribute(FITTED)) {
      k.style.removeProperty("font-size");
      k.removeAttribute(FITTED);
    }
    // (In a table only a short one: a long one would widen its column.)
    const short = () => (k.querySelector(".katex-html")?.textContent?.length ?? 0) <= SHORT;
    if (!k.closest(".katex-display") && (!k.closest("table") || short())) k.style.whiteSpace = "nowrap";
  }
  const fits: [HTMLElement, number][] = [];
  const broken: HTMLElement[] = [];
  for (const k of equations) {
    const box = k.querySelector<HTMLElement>(".katex-html");
    const line = k.closest<HTMLElement>(".katex-display") ?? k.parentElement?.closest<HTMLElement>("p, li, div");
    if (!box || !line || line.closest("table")) continue;
    // A display equation's box is a block as wide as its line: its content's width is the scroll width
    const width = Math.max(box.scrollWidth, box.getBoundingClientRect().width);
    const available = line.clientWidth;
    if (available <= 0) continue;
    if (k.style.whiteSpace && width > WHOLE * available) {
      broken.push(k);
      // (One that breaks over two lines is as wide as its widest piece.)
      const piece = Math.max(...[...box.querySelectorAll<HTMLElement>(":scope > .base")].map((b) => b.getBoundingClientRect().width));
      if (piece <= available) continue;
    }
    if (width <= available) continue;
    const size = parseFloat(getComputedStyle(k).fontSize);
    fits.push([k, size * Math.max(MIN_SCALE, (available - 1) / width)]);
  }
  for (const k of broken) k.style.removeProperty("white-space");
  for (const [k, px] of fits) {
    // The display rule sets its size with !important
    k.style.setProperty("font-size", `${px}px`, "important");
    k.setAttribute(FITTED, "");
  }
}
