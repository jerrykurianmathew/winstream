import { describe, expect, it } from "vitest";
import {
  DEFAULT_SUBTITLE_STYLE,
  buildWebCueCss,
  getSubtitleScaleFactor,
  getVttCueLinePct,
  toMpvSubtitleStyle,
} from "../subtitleStyle";

describe("subtitleStyle helpers", () => {
  it("defaults to transparent background with crisp outline", () => {
    expect(DEFAULT_SUBTITLE_STYLE.background).toBe("transparent");
    expect(DEFAULT_SUBTITLE_STYLE.edge).toBe("outline");
    expect(DEFAULT_SUBTITLE_STYLE.overrideEmbedded).toBe(true);
  });

  it("builds web ::cue CSS with transparent backdrop and scaling vh font sizes", () => {
    const baseCss = buildWebCueCss(DEFAULT_SUBTITLE_STYLE);
    expect(baseCss).toContain("background-color: transparent !important");
    expect(baseCss).toContain("font-size: 3.80vh !important");
    expect(baseCss).toContain("font-weight: 700 !important");
    expect(baseCss).toContain("-webkit-media-text-track-display-backdrop");

    const bigYellowCss = buildWebCueCss({
      ...DEFAULT_SUBTITLE_STYLE,
      size: "xxl",
      color: "yellow",
      background: "dark",
      edge: "shadow",
      bold: false,
    });
    expect(bigYellowCss).toContain("font-size: 6.84vh !important");
    expect(bigYellowCss).toContain("color: #FEF08A !important");
    expect(bigYellowCss).toContain("background-color: rgba(0, 0, 0, 0.55) !important");
    expect(bigYellowCss).toContain("font-weight: 400 !important");
    expect(getSubtitleScaleFactor("xxl")).toBeGreaterThan(getSubtitleScaleFactor("xs"));
    expect(getVttCueLinePct("default")).toBe("auto");
    expect(getVttCueLinePct("high")).toBe(68);
  });

  it("maps subtitle preferences to valid mpv hex colors and properties", () => {
    const mpv = toMpvSubtitleStyle(DEFAULT_SUBTITLE_STYLE);
    expect(mpv.backColor).toBe("#00000000");
    expect(mpv.color).toBe("#FFFFFF");
    expect(mpv.pos).toBe(92);
    expect(mpv.overrideAss).toBe(true);
    expect(mpv.borderSize).toBeGreaterThan(2);

    const solid = toMpvSubtitleStyle({
      ...DEFAULT_SUBTITLE_STYLE,
      background: "solid",
      edge: "none",
      position: "raised",
      overrideEmbedded: false,
    });
    expect(solid.backColor).toBe("#EB000000");
    expect(solid.borderSize).toBe(0);
    expect(solid.shadowOffset).toBe(0);
    expect(solid.pos).toBe(82);
    expect(solid.overrideAss).toBe(false);
  });
});
