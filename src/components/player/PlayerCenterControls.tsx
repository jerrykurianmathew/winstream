import { Pause, Play, RotateCcw, RotateCw, SkipForward } from "lucide-react";
import type { SkipInterval } from "../../lib/features";

interface PlayerCenterControlsProps {
  playing: boolean;
  hudVisible: boolean;
  onTogglePlayPause: () => void;
  onSeekRelative: (deltaSecs: number) => void;
}

export function PlayerCenterControls({
  playing,
  hudVisible,
  onTogglePlayPause,
  onSeekRelative,
}: PlayerCenterControlsProps) {
  return (
    <div
      className={`flex items-center gap-6 transition-opacity duration-200 ${
        hudVisible ? "opacity-100" : "opacity-0"
      }`}
    >
      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          onSeekRelative(-10);
        }}
        onDoubleClick={(e) => e.stopPropagation()}
        aria-label="Rewind 10 seconds"
        className="pointer-events-auto flex h-12 w-12 items-center justify-center rounded-full bg-black/55 text-white backdrop-blur-sm transition-transform hover:scale-105 hover:bg-black/75"
      >
        <RotateCcw className="h-5 w-5" />
      </button>

      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          onTogglePlayPause();
        }}
        onDoubleClick={(e) => e.stopPropagation()}
        aria-label={playing ? "Pause" : "Play"}
        className="pointer-events-auto flex h-16 w-16 items-center justify-center rounded-full bg-[#6366f1] text-white shadow-2xl transition-transform hover:scale-105 hover:bg-[#4f46e5]"
      >
        {playing ? (
          <Pause className="h-7 w-7 fill-current" />
        ) : (
          <Play className="ml-0.5 h-7 w-7 fill-current" />
        )}
      </button>

      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          onSeekRelative(10);
        }}
        onDoubleClick={(e) => e.stopPropagation()}
        aria-label="Forward 10 seconds"
        className="pointer-events-auto flex h-12 w-12 items-center justify-center rounded-full bg-black/55 text-white backdrop-blur-sm transition-transform hover:scale-105 hover:bg-black/75"
      >
        <RotateCw className="h-5 w-5" />
      </button>
    </div>
  );
}

interface PlayerSkipButtonProps {
  interval: SkipInterval;
  onSkip: () => void;
}

export function PlayerSkipButton({ interval, onSkip }: PlayerSkipButtonProps) {
  return (
    <button
      type="button"
      onClick={(e) => {
        e.stopPropagation();
        onSkip();
      }}
      onDoubleClick={(e) => e.stopPropagation()}
      className="pointer-events-auto absolute right-6 bottom-4 inline-flex h-10 items-center gap-2 rounded-lg border border-white/25 bg-black/80 px-4 text-[13px] font-semibold text-white shadow-xl backdrop-blur-sm transition-colors hover:bg-[#6366f1]"
    >
      <SkipForward className="h-4 w-4" />
      <span>{interval.label}</span>
    </button>
  );
}
