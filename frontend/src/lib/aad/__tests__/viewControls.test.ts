import { describe, expect, it } from "vitest";
import {
  MAX_COMPARE_RATIO,
  MAX_ZOOM,
  MIN_COMPARE_RATIO,
  MIN_ZOOM,
  UNATTRIBUTED_LAYER,
  clampCompareRatio,
  clampZoom,
  groupSvgByLayer,
  initialLayerVisibility,
  layerStrokeColor,
  panBy,
  parseSvgDocument,
  parseSvgLayerGroups,
  toggleLayer,
  visibleLayers,
  zoomBy,
  type LayerDescriptor,
} from "../viewControls";

const LAYERS: LayerDescriptor[] = [
  { name: "OUTLINE", preview_color: "#e5e7eb" },
  { name: "CENTER", preview_color: "#ef4444" },
  { name: "DIM", preview_color: "#34d399" },
  { name: "FRAME", preview_color: "#94a3b8" },
];

const BACKEND_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 297 210" width="297mm" height="210mm" style="background:#e2e8f0" data-paper-width="297" data-paper-height="210">
<rect x="0" y="0" width="297" height="210" fill="#ffffff"/>
<line x1="10" y1="10" x2="50" y2="10" stroke="#0f172a" stroke-width="0.35" fill="none"/>
<circle cx="80" cy="80" r="12" stroke="#ef4444" stroke-width="0.25" fill="none" stroke-dasharray="12 2 2 2"/>
<text x="20" y="30" font-family="SimSun, Microsoft YaHei, sans-serif" font-size="3" fill="#047857" transform="rotate(-90 20 30)">孔 &lt;A&amp;B&gt;</text>
</svg>`;

describe("AAD viewControls layer visibility", () => {
  it("seeds layer visibility from backend flags and toggles immutably", () => {
    const initial = initialLayerVisibility([
      { name: "OUTLINE", visible: true },
      { name: "CENTER", visible: false },
    ]);
    expect(initial).toEqual({ OUTLINE: true, CENTER: false });
    const next = toggleLayer(initial, "OUTLINE");
    expect(next).toEqual({ OUTLINE: false, CENTER: false });
    expect(initial.OUTLINE).toBe(true);
    expect(toggleLayer(initial, "MISSING")).toBe(initial);
    expect(toggleLayer(next, "OUTLINE").OUTLINE).toBe(true);
  });

  it("lists visible layer names in drawing order", () => {
    const state = { OUTLINE: true, CENTER: false, DIM: true, FRAME: false };
    expect(visibleLayers(LAYERS, state)).toEqual(["OUTLINE", "DIM"]);
    expect(visibleLayers(LAYERS, {})).toEqual([]);
  });

  it("maps backend preview colors to light-theme ink and attributes SVG groups", () => {
    expect(layerStrokeColor("#e5e7eb")).toBe("#0f172a");
    expect(layerStrokeColor("#34d399")).toBe("#047857");
    expect(layerStrokeColor("#ef4444")).toBe("#ef4444");
    expect(layerStrokeColor("#34d399", false)).toBe("#34d399");

    const groups = parseSvgLayerGroups(BACKEND_SVG, LAYERS);
    expect(groups.map((g) => g.layer)).toEqual([UNATTRIBUTED_LAYER, "OUTLINE", "CENTER", "DIM"]);
    expect(groups.find((g) => g.layer === "DIM")?.elements[0].text).toBe("孔 <A&B>");
    expect(groups.find((g) => g.layer === "CENTER")?.elements[0].attrs["stroke-dasharray"]).toBe("12 2 2 2");
  });

  it("groups parsed documents independently of markup order", () => {
    const model = parseSvgDocument(BACKEND_SVG);
    expect(model).not.toBeNull();
    expect(model?.viewBox).toBe("0 0 297 210");
    expect(model?.background).toBe("#e2e8f0");
    const groups = groupSvgByLayer(model!, LAYERS);
    expect(groups.reduce((n, g) => n + g.elements.length, 0)).toBe(model?.elements.length);
  });

  it("rejects dangerous SVG markup via strict whitelist sanitizer", () => {
    const malicious = `<svg viewBox="0 0 100 100"><script>alert(1)</script><foreignObject><div>x</div></foreignObject><image href="javascript:alert(1)"/><line x1="1" y1="1" x2="2" y2="2" stroke="#0f172a" onclick="alert(1)"/><line x1="3" y1="3" x2="4" y2="4" stroke="#0f172a" stroke-width="0.3"/></svg>`;
    const model = parseSvgDocument(malicious);
    expect(model).not.toBeNull();
    expect(model?.elements).toHaveLength(1);
    expect(model?.elements[0].tag).toBe("line");
    expect(Object.keys(model!.elements[0].attrs)).not.toContain("onclick");
    expect(parseSvgDocument('<svg viewBox="0 0 100 100" onload="alert(1)"></svg>')).toBeNull();
    expect(parseSvgDocument("<svg viewBox=\"bad\"></svg>")).toBeNull();
    expect(parseSvgDocument("not svg")).toBeNull();
  });
});

describe("AAD viewControls zoom, pan and compare math", () => {
  it("clamps zoom to [0.5, 3] and handles invalid numbers", () => {
    expect(clampZoom(0.1)).toBe(MIN_ZOOM);
    expect(clampZoom(99)).toBe(MAX_ZOOM);
    expect(clampZoom(Number.NaN)).toBe(1);
    expect(zoomBy(1, 0.25)).toBe(1.25);
    expect(zoomBy(2.9, 0.25)).toBe(MAX_ZOOM);
    expect(zoomBy(0.6, -0.25)).toBe(MIN_ZOOM);
    expect(zoomBy(1, Number.NaN)).toBe(1);
  });

  it("pans by deltas and respects optional bounds", () => {
    expect(panBy({ x: 10, y: 20 }, 5, -8)).toEqual({ x: 15, y: 12 });
    expect(panBy({ x: 10, y: 20 }, Number.NaN, 3)).toEqual({ x: 10, y: 23 });
    expect(
      panBy({ x: 90, y: -90 }, 50, -50, { minX: -100, maxX: 100, minY: -100, maxY: 100 }),
    ).toEqual({ x: 100, y: -100 });
  });

  it("clamps compare slider ratio inside [0.05, 0.95]", () => {
    expect(clampCompareRatio(-2)).toBe(MIN_COMPARE_RATIO);
    expect(clampCompareRatio(3)).toBe(MAX_COMPARE_RATIO);
    expect(clampCompareRatio(0.5)).toBe(0.5);
    expect(clampCompareRatio(0.12345)).toBe(0.123);
    expect(clampCompareRatio(Number.NaN)).toBe(0.5);
  });
});
