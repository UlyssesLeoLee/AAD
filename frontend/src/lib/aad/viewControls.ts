/**
 * Pure view-control helpers for the AAD CAD workbench.
 *
 * Security contract for SVG rendering:
 * The backend SVG (`/api/aad/jobs/:id/file/svg`) is NEVER injected with
 * `dangerouslySetInnerHTML`. `parseSvgDocument` is a DOM-free, strict whitelist
 * parser that converts the known Rust renderer output into plain data
 * (`SvgPrimitive[]`). Unknown tags, `on*` attributes, `href`/`xlink:href`,
 * `<script>`, `<foreignObject>`, `<style>` and CSS `url(...)` values are
 * discarded. React then renders only explicit SVG elements inside `<g
 * data-layer="...">` groups, so layer visibility is a real DOM attribute toggle
 * (`display="none"`) rather than untrusted markup injection.
 */

export type LayerVisibilityState = Record<string, boolean>;

export interface LayerDescriptor {
  name: string;
  preview_color: string;
  visible?: boolean;
}

export interface Point2 {
  x: number;
  y: number;
}

export type SvgPrimitiveTag = "rect" | "line" | "circle" | "polyline" | "polygon" | "text";

export interface SvgPrimitive {
  tag: SvgPrimitiveTag;
  attrs: Record<string, string>;
  text?: string;
}

export interface SvgDocumentModel {
  viewBox: string;
  background: string;
  paperFill: string;
  elements: SvgPrimitive[];
}

export interface SvgLayerGroup {
  /** Layer name from `drawing.layers`, or `"__base"` for unattributed sheet chrome. */
  layer: string;
  elements: SvgPrimitive[];
}

export const MIN_ZOOM = 0.5;
export const MAX_ZOOM = 3;
export const ZOOM_STEP = 0.25;
export const MIN_COMPARE_RATIO = 0.05;
export const MAX_COMPARE_RATIO = 0.95;
export const UNATTRIBUTED_LAYER = "__base";

const LIGHT_THEME_STROKE: Record<string, string> = {
  "#e5e7eb": "#0f172a",
  "#fbbf24": "#92400e",
  "#34d399": "#047857",
  "#22d3ee": "#0369a1",
  "#9ca3af": "#475569",
};

const NUM = /^-?\d+(?:\.\d+)?$/;
const POINTS = /^-?\d+(?:\.\d+)?(?:[,\s]+-?\d+(?:\.\d+)?)+$/;
const COLOR = /^#[0-9a-fA-F]{3,8}$|^none$/;
const DASH = /^\d+(?:\.\d+)?(?:\s+\d+(?:\.\d+)?)*$/;
const FONT = /^[A-Za-z0-9 ,\-]+$/;
const ROTATE = /^rotate\(\s*-?\d+(?:\.\d+)?\s+-?\d+(?:\.\d+)?\s+-?\d+(?:\.\d+)?\s*\)$/;
const VIEWBOX = /^\d+(?:\.\d+)?\s+\d+(?:\.\d+)?\s+\d+(?:\.\d+)?\s+\d+(?:\.\d+)?$/;
const ROOT_STYLE = /^background:\s*(#[0-9a-fA-F]{3,8})$/;
const MM = /^\d+(?:\.\d+)?mm$/;
const ROOT_ATTRS: Record<string, RegExp> = {
  xmlns: /^http:\/\/www\.w3\.org\/2000\/svg$/,
  viewBox: VIEWBOX,
  width: MM,
  height: MM,
  "data-paper-width": NUM,
  "data-paper-height": NUM,
  style: ROOT_STYLE,
};

const ALLOWED_ATTRS: Record<SvgPrimitiveTag, Record<string, RegExp>> = {
  rect: { x: NUM, y: NUM, width: NUM, height: NUM, fill: COLOR, stroke: COLOR, "stroke-width": NUM, "stroke-dasharray": DASH },
  line: { x1: NUM, y1: NUM, x2: NUM, y2: NUM, fill: COLOR, stroke: COLOR, "stroke-width": NUM, "stroke-dasharray": DASH },
  circle: { cx: NUM, cy: NUM, r: NUM, fill: COLOR, stroke: COLOR, "stroke-width": NUM, "stroke-dasharray": DASH },
  polyline: { points: POINTS, fill: COLOR, stroke: COLOR, "stroke-width": NUM, "stroke-dasharray": DASH },
  polygon: { points: POINTS, fill: COLOR, stroke: COLOR, "stroke-width": NUM, "stroke-dasharray": DASH },
  text: { x: NUM, y: NUM, "font-family": FONT, "font-size": NUM, fill: COLOR, transform: ROTATE },
};

const PRIMITIVE_TAGS = new Set<string>(Object.keys(ALLOWED_ATTRS));
const MAX_ELEMENTS = 20_000;
const ATTR_RE = /([a-zA-Z_:][\w:.-]*)\s*=\s*"([^"]*)"/g;

function decodeXmlText(raw: string): string {
  return raw
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&amp;/g, "&");
}

function parseAttributes(raw: string, spec: Record<string, RegExp>): Record<string, string> | null {
  if (raw.includes("'")) return null;
  const out: Record<string, string> = {};
  let cursor = 0;
  ATTR_RE.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = ATTR_RE.exec(raw)) !== null) {
    if (raw.slice(cursor, match.index).trim().length > 0) return null;
    cursor = ATTR_RE.lastIndex;
    const [full, name, value] = match;
    const rule = spec[name];
    if (!rule || !rule.test(value)) return null;
    out[name] = value;
    void full;
  }
  if (raw.slice(cursor).trim().length > 0) return null;
  return out;
}

/** Initial chip state seeded from `drawing.layers` (`visible` flag from backend). */
export function initialLayerVisibility(layers: Array<Pick<LayerDescriptor, "name" | "visible">>): LayerVisibilityState {
  const state: LayerVisibilityState = {};
  for (const layer of layers) state[layer.name] = layer.visible !== false;
  return state;
}

/** Return a new visibility map with one layer flipped; unknown names are ignored. */
export function toggleLayer(state: LayerVisibilityState, name: string): LayerVisibilityState {
  if (!Object.prototype.hasOwnProperty.call(state, name)) return state;
  return { ...state, [name]: !state[name] };
}

/** Layer names currently visible, in the order given by `layers`. */
export function visibleLayers(layers: Array<Pick<LayerDescriptor, "name">>, state: LayerVisibilityState): string[] {
  return layers.map((l) => l.name).filter((name) => state[name] === true);
}

export function clampZoom(value: number): number {
  if (!Number.isFinite(value)) return 1;
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, value));
}

export function zoomBy(current: number, delta: number): number {
  if (!Number.isFinite(delta)) return clampZoom(current);
  return clampZoom(Math.round((current + delta) * 100) / 100);
}

export interface PanBounds {
  minX: number;
  maxX: number;
  minY: number;
  maxY: number;
}

export function panBy(current: Point2, dx: number, dy: number, bounds?: PanBounds): Point2 {
  const sx = Number.isFinite(dx) ? dx : 0;
  const sy = Number.isFinite(dy) ? dy : 0;
  const next = { x: (Number.isFinite(current.x) ? current.x : 0) + sx, y: (Number.isFinite(current.y) ? current.y : 0) + sy };
  if (!bounds) return next;
  return {
    x: Math.min(bounds.maxX, Math.max(bounds.minX, next.x)),
    y: Math.min(bounds.maxY, Math.max(bounds.minY, next.y)),
  };
}

/** Compare slider ratio in [0.05, 0.95]; NaN falls back to 0.5. */
export function clampCompareRatio(value: number): number {
  if (!Number.isFinite(value)) return 0.5;
  return Math.min(MAX_COMPARE_RATIO, Math.max(MIN_COMPARE_RATIO, Math.round(value * 1000) / 1000));
}

/** Mirrors `crates/domain-cad/src/svg.rs` light-theme stroke mapping for layer attribution. */
export function layerStrokeColor(previewColor: string, lightTheme = true): string {
  const normalized = previewColor.trim().toLowerCase();
  if (lightTheme && LIGHT_THEME_STROKE[normalized]) return LIGHT_THEME_STROKE[normalized];
  return normalized;
}

export function strokeToLayer(color: string, layers: LayerDescriptor[]): string | null {
  const normalized = color.trim().toLowerCase();
  if (!normalized || normalized === "none") return null;
  for (const layer of layers) {
    if (layerStrokeColor(layer.preview_color) === normalized) return layer.name;
  }
  return null;
}

/** Strictly parse backend SVG text into whitelisted primitives (no DOM, no innerHTML). */
export function parseSvgDocument(svg: string): SvgDocumentModel | null {
  if (typeof svg !== "string" || svg.length === 0 || svg.length > 4_000_000) return null;
  const cleaned = svg.replace(/^\s*<\?xml[^>]*\?>/i, "").trim();
  const rootMatch = /^<svg\b([^>]*)>([\s\S]*)<\/svg>\s*$/i.exec(cleaned);
  if (!rootMatch) return null;
  const rootAttrs = parseAttributes(rootMatch[1], ROOT_ATTRS);
  if (!rootAttrs?.viewBox) return null;
  const bgMatch = rootAttrs.style ? ROOT_STYLE.exec(rootAttrs.style) : null;
  const background = bgMatch?.[1] ?? "#e2e8f0";

  const elements: SvgPrimitive[] = [];
  const body = rootMatch[2];
  const tokenRe = /<(\/?)([a-zA-Z][\w:-]*)([^>]*?)(\/?)>|([^<]+)/g;
  let openText: SvgPrimitive | null = null;
  let token: RegExpExecArray | null;
  while ((token = tokenRe.exec(body)) !== null) {
    const [full, closing, rawTag, rawAttrs, selfClosing, textChunk] = token;
    if (textChunk !== undefined) {
      if (openText) openText.text = (openText.text ?? "") + decodeXmlText(textChunk);
      continue;
    }
    const tag = rawTag.toLowerCase();
    if (closing) {
      if (tag !== "text") continue; // drop unknown closing tags (e.g. stripped <script>)
      if (!openText || elements.length >= MAX_ELEMENTS) return null;
      elements.push(openText);
      openText = null;
      continue;
    }
    if (openText) return null;
    if (!PRIMITIVE_TAGS.has(tag)) continue; // silently drop script/foreignObject/style/image/use/...
    if (selfClosing !== "/" && tag === "text") {
      const attrs = parseAttributes(rawAttrs, ALLOWED_ATTRS.text);
      if (!attrs) continue;
      openText = { tag: "text", attrs, text: "" };
      continue;
    }
    if (selfClosing !== "/") continue; // only <text> may be paired; other tags must be self-closing
    const attrs = parseAttributes(rawAttrs, ALLOWED_ATTRS[tag as SvgPrimitiveTag]);
    if (!attrs) continue;
    if (elements.length >= MAX_ELEMENTS) return null;
    elements.push({ tag: tag as SvgPrimitiveTag, attrs });
    void full;
  }
  if (openText) return null;
  const paperFill = elements.find((e) => e.tag === "rect" && e.attrs.fill && e.attrs.fill !== "none")?.attrs.fill ?? "#ffffff";
  return { viewBox: rootAttrs.viewBox, background, paperFill, elements };
}

/** Group parsed SVG primitives by the CAD layer whose stroke color matches them. */
export function groupSvgByLayer(model: SvgDocumentModel, layers: LayerDescriptor[]): SvgLayerGroup[] {
  const order: string[] = [];
  const byLayer = new Map<string, SvgPrimitive[]>();
  for (const element of model.elements) {
    const paint = element.attrs.stroke ?? element.attrs.fill ?? "";
    const name = strokeToLayer(paint, layers) ?? UNATTRIBUTED_LAYER;
    let bucket = byLayer.get(name);
    if (!bucket) {
      bucket = [];
      byLayer.set(name, bucket);
      order.push(name);
    }
    bucket.push(element);
  }
  return order.map((layer) => ({ layer, elements: byLayer.get(layer) ?? [] }));
}

/** Convenience: parse backend SVG and produce `<g data-layer>` view groups. */
export function parseSvgLayerGroups(svg: string, layers: LayerDescriptor[]): SvgLayerGroup[] {
  const model = parseSvgDocument(svg);
  return model ? groupSvgByLayer(model, layers) : [];
}
