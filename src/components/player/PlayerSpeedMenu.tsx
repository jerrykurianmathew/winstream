import { Check, Gauge } from "lucide-react";

const SPEED_OPTIONS = [0.5, 0.75, 1, 1.25, 1.5, 2];

interface PlayerSpeedMenuProps {
  speed: number;
  open: boolean;
  onToggle: () => void;
  onSelectSpeed: (rate: number) => void;
  buttonClassName?: string;
}

export function PlayerSpeedMenu({
  speed,
  open,
  onToggle,
  onSelectSpeed,
  buttonClassName = "inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/55 px-3 text-[12px] font-medium text-white tabular-nums hover:bg-white/15",
}: PlayerSpeedMenuProps) {
  return (
    <div className="relative">
      <button type="button" onClick={onToggle} className={buttonClassName}>
        <Gauge className="h-3.5 w-3.5 text-zinc-300" />
        <span>{speed}x</span>
      </button>

      {open && (
        <div className="absolute top-11 right-0 z-30 w-36 rounded-xl border border-[#27272a] bg-[#18181b]/95 p-1.5 shadow-2xl backdrop-blur-md">
          {SPEED_OPTIONS.map((spd) => (
            <button
              key={spd}
              type="button"
              onClick={() => onSelectSpeed(spd)}
              className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[12px] text-[#fafafa] tabular-nums hover:bg-[#27272a]"
            >
              <span>{spd}x</span>
              {Math.abs(speed - spd) < 0.01 && (
                <Check className="h-3.5 w-3.5 text-indigo-400" />
              )}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
