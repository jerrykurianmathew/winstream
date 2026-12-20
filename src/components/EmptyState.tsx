import type { LucideIcon } from "lucide-react";

interface EmptyStateProps {
  icon: LucideIcon;
  title: string;
  description: string;
  actionLabel?: string;
  onAction?: () => void;
  secondaryLabel?: string;
  onSecondary?: () => void;
}

export function EmptyState({
  icon: Icon,
  title,
  description,
  actionLabel,
  onAction,
  secondaryLabel,
  onSecondary,
}: EmptyStateProps) {
  return (
    <div className="mx-auto flex max-w-sm flex-col items-center justify-center py-16 text-center">
      <div className="mb-4 flex h-11 w-11 items-center justify-center rounded-xl border border-[#27272a] bg-[#18181b] text-[#a1a1aa]">
        <Icon className="h-5 w-5" />
      </div>
      <h2 className="text-[15px] font-semibold text-[#fafafa]">{title}</h2>
      <p className="mt-1.5 text-[13px] leading-relaxed text-[#a1a1aa]">{description}</p>
      {(actionLabel || secondaryLabel) && (
        <div className="mt-5 flex flex-wrap items-center justify-center gap-2.5">
          {actionLabel && onAction && (
            <button
              type="button"
              onClick={onAction}
              className="h-9 rounded-lg bg-[#6366f1] px-4 text-[12px] font-medium text-white transition-colors duration-150 hover:bg-[#4f46e5] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              {actionLabel}
            </button>
          )}
          {secondaryLabel && onSecondary && (
            <button
              type="button"
              onClick={onSecondary}
              className="h-9 rounded-lg border border-[#27272a] bg-[#18181b] px-4 text-[12px] font-medium text-[#fafafa] transition-colors duration-150 hover:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              {secondaryLabel}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
