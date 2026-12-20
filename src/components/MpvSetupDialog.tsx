import { AlertTriangle, Check, Copy, RefreshCw, X } from "lucide-react";
import { useState } from "react";
import { useAppStore } from "../store/useAppStore";

export function MpvSetupDialog() {
  const {
    mpvDialogOpen,
    setMpvDialogOpen,
    mpvStatus,
    settings,
    recheckMpv,
    saveSettings,
    pushToast,
  } = useAppStore();

  const [customPath, setCustomPath] = useState(settings.customMpvPath);
  const [copied, setCopied] = useState(false);
  const [checking, setChecking] = useState(false);

  if (!mpvDialogOpen) {
    return null;
  }

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(mpvStatus.installCommand);
      setCopied(true);
      pushToast("info", "Copied winget command to clipboard");
      window.setTimeout(() => setCopied(false), 2000);
    } catch {
      pushToast("error", "Clipboard access failed");
    }
  };

  const handleSaveAndRecheck = async () => {
    setChecking(true);
    try {
      await saveSettings({ customMpvPath: customPath });
      const status = await recheckMpv(customPath || undefined);
      if (status.found) {
        pushToast("success", "mpv detected and ready", status.executablePath);
        setMpvDialogOpen(false);
      } else {
        pushToast(
          "error",
          status.customPathInvalid ? "Custom mpv path does not exist" : "mpv still not found"
        );
      }
    } finally {
      setChecking(false);
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="mpv-dialog-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[#09090b]/80 p-4"
      onClick={() => setMpvDialogOpen(false)}
    >
      <div
        className="w-full max-w-lg rounded-xl border border-[#27272a] bg-[#18181b] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start justify-between border-b border-[#27272a] p-5">
          <div className="flex items-center gap-3">
            <div
              className={`flex h-9 w-9 items-center justify-center rounded-lg border ${
                mpvStatus.found
                  ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-400"
                  : "border-amber-500/30 bg-amber-500/10 text-amber-400"
              }`}
            >
              {mpvStatus.found ? (
                <Check className="h-5 w-5" />
              ) : (
                <AlertTriangle className="h-5 w-5" />
              )}
            </div>
            <div>
              <h2 id="mpv-dialog-title" className="text-[15px] font-semibold text-[#fafafa]">
                {mpvStatus.found ? "mpv Player Ready" : "mpv Player Not Found"}
              </h2>
              <p className="text-[12px] text-[#a1a1aa]">
                Native hardware-accelerated playback engine
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={() => setMpvDialogOpen(false)}
            aria-label="Close mpv dialog"
            className="flex h-8 w-8 items-center justify-center rounded-lg text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4 p-5 text-[13px] text-[#a1a1aa]">
          <p className="leading-relaxed">
            WinStream launches <code className="font-mono text-[#fafafa]">mpv</code> externally
            with <code className="font-mono text-[#fafafa]">--hwdec=auto-safe</code> so playback
            stays smooth while keeping idle memory low.
          </p>

          {mpvStatus.found && mpvStatus.executablePath && (
            <div className="rounded-lg border border-emerald-500/30 bg-emerald-500/10 p-3 font-mono text-[12px] text-emerald-300">
              Active executable: {mpvStatus.executablePath}
            </div>
          )}

          {!mpvStatus.found && (
            <div>
              <label className="mb-1.5 block text-[12px] font-medium text-[#fafafa]">
                Install via Windows Package Manager (PowerShell / Terminal)
              </label>
              <div className="flex items-center justify-between gap-2 rounded-lg border border-[#27272a] bg-[#09090b] px-3 py-2.5">
                <code className="font-mono text-[13px] text-[#fafafa]">
                  {mpvStatus.installCommand}
                </code>
                <button
                  type="button"
                  onClick={() => void handleCopy()}
                  className="inline-flex h-8 items-center gap-1.5 rounded-md border border-[#27272a] bg-[#18181b] px-2.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
                >
                  {copied ? (
                    <Check className="h-3.5 w-3.5 text-emerald-400" />
                  ) : (
                    <Copy className="h-3.5 w-3.5" />
                  )}
                  <span>{copied ? "Copied" : "Copy"}</span>
                </button>
              </div>
            </div>
          )}

          <div>
            <label
              htmlFor="mpv-custom-path"
              className="mb-1.5 block text-[12px] font-medium text-[#fafafa]"
            >
              Custom mpv.exe Path (Optional)
            </label>
            <input
              id="mpv-custom-path"
              type="text"
              value={customPath}
              onChange={(e) => setCustomPath(e.target.value)}
              placeholder="C:\Tools\mpv\mpv.exe (leave blank to search PATH)"
              className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 font-mono text-[12px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
            />
          </div>
        </div>

        <div className="flex items-center justify-end gap-2.5 border-t border-[#27272a] bg-[#111114] px-5 py-3.5">
          <button
            type="button"
            onClick={() => setMpvDialogOpen(false)}
            className="h-9 rounded-lg border border-[#27272a] bg-[#18181b] px-4 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
          >
            Close
          </button>
          <button
            type="button"
            disabled={checking}
            onClick={() => void handleSaveAndRecheck()}
            className="inline-flex h-9 items-center gap-1.5 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${checking ? "animate-spin" : ""}`} />
            <span>{checking ? "Checking..." : "Re-check mpv"}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
