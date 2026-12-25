export type SubtitleSizePreset = "xs" | "s" | "m" | "l" | "xl" | "xxl";
export type SubtitleBgPreset = "transparent" | "light" | "dark" | "solid";
export type SubtitleColorPreset = "white" | "yellow" | "cyan" | "green" | "gray";
export type SubtitleEdgePreset = "outline" | "shadow" | "none";
export type SubtitlePositionPreset = "low" | "default" | "raised" | "high";

export interface SubtitleStylePrefs {
  size: SubtitleSizePreset;
  background: SubtitleBgPreset;
  color: SubtitleColorPreset;
  edge: SubtitleEdgePreset;
  bold: boolean;
  position: SubtitlePositionPreset;
  overrideEmbedded: boolean;
}

export const SUBTITLE_STYLE_STORAGE_KEY = "winstream:subtitleStyle";

export const DEFAULT_SUBTITLE_STYLE: SubtitleStylePrefs = {
  size: "m",
  background: "transparent",
  color: "white",
  edge: "outline",
  bold: true,
  position: "default",
  overrideEmbedded: true,
};

export const SUBTITLE_SIZE_OPTIONS: ReadonlyArray<{ id: SubtitleSizePreset; label: string }> = [
  { id: "xs", label: "XS" },
  { id: "s", label: "S" },
  { id: "m", label: "M" },
  { id: "l", label: "L" },
  { id: "xl", label: "XL" },
  { id: "xxl", label: "XXL" },
];

export const SUBTITLE_BG_OPTIONS: ReadonlyArray<{ id: SubtitleBgPreset; label: string }> = [
  { id: "transparent", label: "Clear" },
  { id: "light", label: "25%" },
  { id: "dark", label: "55%" },
  { id: "solid", label: "Solid" },
];

export const SUBTITLE_COLOR_OPTIONS: ReadonlyArray<{
  id: SubtitleColorPreset;
  label: string;
  hex: string;
}> = [
  { id: "white", label: "White", hex: "#FFFFFF" },
  { id: "yellow", label: "Yellow", hex: "#FEF08A" },
  { id: "cyan", label: "Cyan", hex: "#67E8F9" },
  { id: "green", label: "Green", hex: "#86EFAC" },
  { id: "gray", label: "Gray", hex: "#D4D4D8" },
];

export const SUBTITLE_EDGE_OPTIONS: ReadonlyArray<{ id: SubtitleEdgePreset; label: string }> = [
  { id: "outline", label: "Outline" },
  { id: "shadow", label: "Shadow" },
  { id: "none", label: "None" },
];

export const SUBTITLE_POSITION_OPTIONS: ReadonlyArray<{
  id: SubtitlePositionPreset;
  label: string;
}> = [
  { id: "low", label: "Low" },
  { id: "default", label: "Default" },
  { id: "raised", label: "Raised" },
  { id: "high", label: "High" },
];

const SIZE_SCALES: Record<SubtitleSizePreset, number> = {
  xs: 0.72,
  s: 0.86,
  m: 1.0,
  l: 1.25,
  xl: 1.5,
  xxl: 1.8,
};

const BG_RGBA: Record<SubtitleBgPreset, string> = {
  transparent: "transparent",
  light: "rgba(0, 0, 0, 0.25)",
  dark: "rgba(0, 0, 0, 0.55)",
  solid: "rgba(0, 0, 0, 0.92)",
};

const BG_MPV_HEX: Record<SubtitleBgPreset, string> = {
  transparent: "#00000000",
  light: "#40000000",
  dark: "#8C000000",
  solid: "#EB000000",
};

const COLOR_HEX: Record<SubtitleColorPreset, string> = {
  white: "#FFFFFF",
  yellow: "#FEF08A",
  cyan: "#67E8F9",
  green: "#86EFAC",
  gray: "#D4D4D8",
};

const EDGE_TEXT_SHADOW: Record<SubtitleEdgePreset, string> = {
  outline:
    "0 0 2px #000, -1.5px -1.5px 0 #000, 1.5px -1.5px 0 #000, -1.5px 1.5px 0 #000, 1.5px 1.5px 0 #000, 0 2px 4px rgba(0,0,0,0.85)",
  shadow: "0 2px 6px rgba(0,0,0,0.95), 0 1px 2px #000",
  none: "none",
};

const MPV_POS: Record<SubtitlePositionPreset, number> = {
  low: 98,
  default: 92,
  raised: 82,
  high: 70,
};

const VTT_LINE: Record<SubtitlePositionPreset, number | "auto"> = {
  low: 94,
  default: "auto",
  raised: 80,
  high: 68,
};

function isValidKey<T extends string>(map: Record<T, unknown>, value: unknown): value is T {
  return typeof value === "string" && Object.prototype.hasOwnProperty.call(map, value);
}

export function loadSubtitleStyle(): SubtitleStylePrefs {
  try {
    const raw = window.localStorage.getItem(SUBTITLE_STYLE_STORAGE_KEY);
    if (!raw) return DEFAULT_SUBTITLE_STYLE;
    const parsed = JSON.parse(raw) as Partial<SubtitleStylePrefs>;
    return {
      size: isValidKey(SIZE_SCALES, parsed.size) ? parsed.size : DEFAULT_SUBTITLE_STYLE.size,
      background: isValidKey(BG_RGBA, parsed.background)
        ? parsed.background
        : DEFAULT_SUBTITLE_STYLE.background,
      color: isValidKey(COLOR_HEX, parsed.color) ? parsed.color : DEFAULT_SUBTITLE_STYLE.color,
      edge: isValidKey(EDGE_TEXT_SHADOW, parsed.edge) ? parsed.edge : DEFAULT_SUBTITLE_STYLE.edge,
      bold: typeof parsed.bold === "boolean" ? parsed.bold : DEFAULT_SUBTITLE_STYLE.bold,
      position: isValidKey(MPV_POS, parsed.position)
        ? parsed.position
        : DEFAULT_SUBTITLE_STYLE.position,
      overrideEmbedded:
        typeof parsed.overrideEmbedded === "boolean"
          ? parsed.overrideEmbedded
          : DEFAULT_SUBTITLE_STYLE.overrideEmbedded,
    };
  } catch {
    return DEFAULT_SUBTITLE_STYLE;
  }
}

export function saveSubtitleStyle(style: SubtitleStylePrefs): void {
  try {
    window.localStorage.setItem(SUBTITLE_STYLE_STORAGE_KEY, JSON.stringify(style));
  } catch {
    // Ignore storage quota/access errors
  }
}

export function getSubtitleScaleFactor(size: SubtitleSizePreset): number {
  return SIZE_SCALES[size];
}

export function getVttCueLinePct(position: SubtitlePositionPreset): number | "auto" {
  return VTT_LINE[position];
}

export function buildWebCueCss(style: SubtitleStylePrefs): string {
  const scale = getSubtitleScaleFactor(style.size);
  const bg = BG_RGBA[style.background];
  const color = COLOR_HEX[style.color];
  const shadow = EDGE_TEXT_SHADOW[style.edge];
  const weight = style.bold ? 700 : 400;
  const fontSizeVh = (scale * 3.8).toFixed(2);
  const rule = [
    `background-color: ${bg} !important`,
    `background: ${bg} !important`,
    `color: ${color} !important`,
    `font-size: ${fontSizeVh}vh !important`,
    `font-weight: ${weight} !important`,
    `text-shadow: ${shadow} !important`,
    `line-height: 1.3 !important`,
  ].join("; ");

  return [
    `.ws-player-video::cue { ${rule}; }`,
    `.ws-player-video::cue(*) { ${rule}; }`,
    `.ws-player-video::-webkit-media-text-track-display-backdrop { background-color: transparent !important; }`,
  ].join("\n");
}

export function toMpvSubtitleStyle(style: SubtitleStylePrefs): {
  scale: number;
  pos: number;
  color: string;
  backColor: string;
  borderSize: number;
  shadowOffset: number;
  bold: boolean;
  overrideAss: boolean;
} {
  return {
    scale: getSubtitleScaleFactor(style.size),
    pos: MPV_POS[style.position],
    color: COLOR_HEX[style.color],
    backColor: BG_MPV_HEX[style.background],
    borderSize: style.edge === "outline" ? 2.6 : style.edge === "shadow" ? 1.2 : 0.0,
    shadowOffset: style.edge === "outline" ? 1 : style.edge === "shadow" ? 3 : 0,
    bold: style.bold,
    overrideAss: style.overrideEmbedded,
  };
}
