import { Upload } from "lucide-react";
import {
  SUBTITLE_BG_OPTIONS,
  SUBTITLE_COLOR_OPTIONS,
  SUBTITLE_EDGE_OPTIONS,
  SUBTITLE_POSITION_OPTIONS,
  SUBTITLE_SIZE_OPTIONS,
  type SubtitleStylePrefs,
} from "../../lib/subtitleStyle";

interface PlayerSubtitleStyleControlsProps {
  delaySecs: number;
  subStyle: SubtitleStylePrefs;
  showOverrideAss?: boolean;
  onLoadLocalClick: () => void;
  onChangeDelay: (nextSecs: number) => void;
  onUpdateStyle: (patch: Partial<SubtitleStylePrefs>) => void;
  onResetStyle: () => void;
  onOsd: (msg: string) => void;
}

const DELAY_BUTTONS: ReadonlyArray<{ label: string; delta: number | null }> = [
  { label: "-0.5", delta: -0.5 },
  { label: "-0.1", delta: -0.1 },
  { label: "0", delta: null },
  { label: "+0.1", delta: 0.1 },
  { label: "+0.5", delta: 0.5 },
];

export function PlayerSubtitleStyleControls({
  delaySecs,
  subStyle,
  showOverrideAss = false,
  onLoadLocalClick,
  onChangeDelay,
  onUpdateStyle,
  onResetStyle,
  onOsd,
}: PlayerSubtitleStyleControlsProps) {
  return (
    <div className="mt-2 space-y-2 border-t border-[#27272a] pt-2">
      <button
        type="button"
        onClick={onLoadLocalClick}
        className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-[12px] font-medium text-indigo-300 hover:bg-[#27272a]"
      >
        <Upload className="h-3.5 w-3.5" />
        <span>Load Local .srt / .vtt</span>
      </button>

      <div className="px-1">
        <div className="mb-1 flex items-center justify-between text-[11px] text-[#71717a]">
          <span>Timing Delay</span>
          <span className="font-mono text-[#d4d4d8] tabular-nums">
            {delaySecs.toFixed(1)}s
          </span>
        </div>
        <div className="flex gap-1">
          {DELAY_BUTTONS.map((btn) => (
            <button
              key={btn.label}
              type="button"
              onClick={() => {
                const next =
                  btn.delta === null ? 0 : Math.round((delaySecs + btn.delta) * 10) / 10;
                onChangeDelay(next);
                onOsd(`Sub delay: ${next.toFixed(1)}s`);
              }}
              className={`h-7 flex-1 rounded text-[11px] tabular-nums hover:bg-[#27272a] ${
                btn.delta === null
                  ? "bg-[#111114] text-[#a1a1aa] hover:text-[#fafafa]"
                  : "bg-[#111114] text-[#fafafa]"
              }`}
            >
              {btn.label}
            </button>
          ))}
        </div>
      </div>

      <div className="px-1">
        <span className="mb-1 block text-[11px] text-[#71717a]">Font Size</span>
        <div className="grid grid-cols-6 gap-1">
          {SUBTITLE_SIZE_OPTIONS.map((sz) => (
            <button
              key={sz.id}
              type="button"
              onClick={() => {
                onUpdateStyle({ size: sz.id });
                onOsd(`Sub size: ${sz.label}`);
              }}
              className={`h-7 rounded text-[10px] font-medium ${
                subStyle.size === sz.id
                  ? "bg-[#6366f1] text-white"
                  : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
              }`}
            >
              {sz.label}
            </button>
          ))}
        </div>
      </div>

      <div className="px-1">
        <span className="mb-1 block text-[11px] text-[#71717a]">Background</span>
        <div className="grid grid-cols-4 gap-1">
          {SUBTITLE_BG_OPTIONS.map((bg) => (
            <button
              key={bg.id}
              type="button"
              onClick={() => {
                onUpdateStyle({ background: bg.id });
                onOsd(`Sub BG: ${bg.label}`);
              }}
              className={`h-7 rounded text-[11px] font-medium ${
                subStyle.background === bg.id
                  ? "bg-[#6366f1] text-white"
                  : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
              }`}
            >
              {bg.label}
            </button>
          ))}
        </div>
      </div>

      <div className="px-1">
        <span className="mb-1 block text-[11px] text-[#71717a]">Text Color</span>
        <div className="flex items-center gap-1.5">
          {SUBTITLE_COLOR_OPTIONS.map((c) => (
            <button
              key={c.id}
              type="button"
              title={c.label}
              aria-label={`Subtitle color ${c.label}`}
              onClick={() => {
                onUpdateStyle({ color: c.id });
                onOsd(`Sub color: ${c.label}`);
              }}
              className={`h-7 flex-1 rounded border text-[10px] font-semibold ${
                subStyle.color === c.id
                  ? "border-indigo-400 ring-1 ring-indigo-400"
                  : "border-[#27272a] hover:border-[#3f3f46]"
              }`}
              style={{ backgroundColor: c.hex }}
            />
          ))}
        </div>
      </div>

      <div className="px-1">
        <span className="mb-1 block text-[11px] text-[#71717a]">Edge Style</span>
        <div className="grid grid-cols-3 gap-1">
          {SUBTITLE_EDGE_OPTIONS.map((edge) => (
            <button
              key={edge.id}
              type="button"
              onClick={() => {
                onUpdateStyle({ edge: edge.id });
                onOsd(`Sub edge: ${edge.label}`);
              }}
              className={`h-7 rounded text-[11px] font-medium ${
                subStyle.edge === edge.id
                  ? "bg-[#6366f1] text-white"
                  : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
              }`}
            >
              {edge.label}
            </button>
          ))}
        </div>
      </div>

      <div className="px-1">
        <span className="mb-1 block text-[11px] text-[#71717a]">Position</span>
        <div className="grid grid-cols-4 gap-1">
          {SUBTITLE_POSITION_OPTIONS.map((pos) => (
            <button
              key={pos.id}
              type="button"
              onClick={() => {
                onUpdateStyle({ position: pos.id });
                onOsd(`Sub position: ${pos.label}`);
              }}
              className={`h-7 rounded text-[10px] font-medium ${
                subStyle.position === pos.id
                  ? "bg-[#6366f1] text-white"
                  : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
              }`}
            >
              {pos.label}
            </button>
          ))}
        </div>
      </div>

      {showOverrideAss ? (
        <>
          <div className="flex gap-1.5 px-1">
            <button
              type="button"
              onClick={() => {
                onUpdateStyle({ bold: !subStyle.bold });
                onOsd(`Sub bold: ${!subStyle.bold ? "On" : "Off"}`);
              }}
              className={`h-7 flex-1 rounded text-[11px] font-semibold ${
                subStyle.bold
                  ? "bg-[#6366f1] text-white"
                  : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
              }`}
            >
              Bold
            </button>
            <button
              type="button"
              onClick={() => {
                onUpdateStyle({ overrideEmbedded: !subStyle.overrideEmbedded });
                onOsd(`Override ASS: ${!subStyle.overrideEmbedded ? "On" : "Off"}`);
              }}
              className={`h-7 flex-1 rounded text-[11px] font-medium ${
                subStyle.overrideEmbedded
                  ? "bg-[#6366f1] text-white"
                  : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
              }`}
            >
              Override ASS
            </button>
          </div>
          <div className="px-1 pt-0.5">
            <button
              type="button"
              onClick={onResetStyle}
              className="h-7 w-full rounded border border-[#27272a] bg-[#111114] text-[11px] font-medium text-[#d4d4d8] hover:bg-[#27272a]"
            >
              Reset Style
            </button>
          </div>
        </>
      ) : (
        <div className="flex gap-1.5 px-1 pt-0.5">
          <button
            type="button"
            onClick={() => {
              onUpdateStyle({ bold: !subStyle.bold });
              onOsd(`Sub bold: ${!subStyle.bold ? "On" : "Off"}`);
            }}
            className={`h-7 flex-1 rounded text-[11px] font-semibold ${
              subStyle.bold
                ? "bg-[#6366f1] text-white"
                : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
            }`}
          >
            Bold
          </button>
          <button
            type="button"
            onClick={onResetStyle}
            className="h-7 flex-1 rounded border border-[#27272a] bg-[#111114] text-[11px] font-medium text-[#d4d4d8] hover:bg-[#27272a]"
          >
            Reset Style
          </button>
        </div>
      )}
    </div>
  );
}
