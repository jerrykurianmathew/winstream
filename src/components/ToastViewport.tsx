import { AlertCircle, CheckCircle2, Info, X } from "lucide-react";
import { useToastState, useToastActions } from "../store/ToastContext";

export function ToastViewport() {
  const toasts = useToastState();
  const { dismissToast } = useToastActions();

  if (toasts.length === 0) {
    return null;
  }

  return (
    <div
      aria-live="polite"
      aria-label="Notifications"
      className="pointer-events-none fixed right-4 bottom-4 z-[60] flex w-80 flex-col gap-2"
    >
      {toasts.map((toast) => {
        const accentClass =
          toast.variant === "success"
            ? "border-l-emerald-500"
            : toast.variant === "error"
              ? "border-l-red-500"
              : "border-l-indigo-500";

        const Icon =
          toast.variant === "success"
            ? CheckCircle2
            : toast.variant === "error"
              ? AlertCircle
              : Info;

        const iconColor =
          toast.variant === "success"
            ? "text-emerald-400"
            : toast.variant === "error"
              ? "text-red-400"
              : "text-indigo-400";

        return (
          <div
            key={toast.id}
            role="status"
            className={`pointer-events-auto flex items-start gap-2.5 rounded-xl border border-[#27272a] border-l-4 ${accentClass} bg-[#18181b] p-3 shadow-2xl`}
          >
            <Icon className={`mt-0.5 h-4 w-4 shrink-0 ${iconColor}`} />
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-medium text-[#fafafa]">{toast.title}</p>
              {toast.detail && (
                <p className="mt-0.5 break-words text-[12px] text-[#a1a1aa]">{toast.detail}</p>
              )}
              {toast.action && (
                <button
                  type="button"
                  onClick={() => {
                    toast.action?.onClick();
                    dismissToast(toast.id);
                  }}
                  className="mt-2 inline-flex h-7 items-center rounded-md border border-indigo-400/40 bg-indigo-500/15 px-2.5 text-[11px] font-semibold text-indigo-200 transition-colors hover:bg-indigo-500/25 hover:text-white focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
                >
                  {toast.action.label}
                </button>
              )}
            </div>
            <button
              type="button"
              onClick={() => dismissToast(toast.id)}
              aria-label="Dismiss notification"
              className="flex h-6 w-6 shrink-0 items-center justify-center rounded text-[#71717a] hover:bg-[#27272a] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
