import { Check, Copy, ExternalLink, RefreshCw, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { openExternalUrl, parseIpcError, simklPollPinAuth, simklStartPinAuth } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";
import type { SimklPinChallenge } from "../types/media";

export function SimklConnectModal() {
  const {
    simklModalOpen,
    setSimklModalOpen,
    simklStatus,
    settings,
    saveSettings,
    refreshAll,
    pushToast,
  } = useAppStore();

  const [clientIdInput, setClientIdInput] = useState(settings.simklClientId);
  const [challenge, setChallenge] = useState<SimklPinChallenge | null>(null);
  const [starting, setStarting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [checkingNow, setCheckingNow] = useState(false);
  const inFlightRef = useRef(false);
  const consecutiveErrorsRef = useRef(0);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    setClientIdInput(settings.simklClientId);
  }, [settings.simklClientId]);

  useEffect(() => {
    if (!simklModalOpen) {
      setChallenge(null);
      setErrorMsg(null);
      return;
    }
    if (!simklStatus.hasClientId) return;

    let active = true;
    setStarting(true);
    setErrorMsg(null);

    (async () => {
      try {
        const res = await simklStartPinAuth();
        if (active) setChallenge(res);
      } catch (err) {
        if (active) setErrorMsg(parseIpcError(err).message);
      } finally {
        if (active) setStarting(false);
      }
    })();

    return () => {
      active = false;
    };
  }, [simklModalOpen, simklStatus.hasClientId]);

  const pollOnce = useCallback(
    async (manual = false) => {
      if (!simklModalOpen || !challenge || inFlightRef.current) return;
      if (!manual && document.hidden) return;
      inFlightRef.current = true;
      if (manual) setCheckingNow(true);
      try {
        const res = await simklPollPinAuth(challenge.deviceCode);
        consecutiveErrorsRef.current = 0;
        setErrorMsg(null);
        if (res.status === "authorized") {
          if (timerRef.current !== null) {
            window.clearInterval(timerRef.current);
            timerRef.current = null;
          }
          await refreshAll();
          pushToast(
            "success",
            "Simkl connected",
            res.username ? `Signed in as ${res.username}` : undefined
          );
          setSimklModalOpen(false);
        } else if (res.status === "error") {
          if (timerRef.current !== null) {
            window.clearInterval(timerRef.current);
            timerRef.current = null;
          }
          setErrorMsg(res.message ?? "PIN expired or authorization denied");
          setChallenge(null);
        }
      } catch (err) {
        consecutiveErrorsRef.current += 1;
        if (manual || consecutiveErrorsRef.current >= 3) {
          setErrorMsg(
            `Temporary network error while checking Simkl (retrying...): ${parseIpcError(err).message}`
          );
        }
      } finally {
        inFlightRef.current = false;
        if (manual) setCheckingNow(false);
      }
    },
    [challenge, pushToast, refreshAll, setSimklModalOpen, simklModalOpen]
  );

  useEffect(() => {
    if (!simklModalOpen || !challenge) return;
    consecutiveErrorsRef.current = 0;
    const intervalMs = Math.max(3, challenge.interval) * 1000;

    timerRef.current = window.setInterval(() => {
      void pollOnce(false);
    }, intervalMs);

    const onVisibilityOrFocus = () => {
      if (!document.hidden) {
        void pollOnce(false);
      }
    };
    document.addEventListener("visibilitychange", onVisibilityOrFocus);
    window.addEventListener("focus", onVisibilityOrFocus);

    return () => {
      if (timerRef.current !== null) {
        window.clearInterval(timerRef.current);
        timerRef.current = null;
      }
      document.removeEventListener("visibilitychange", onVisibilityOrFocus);
      window.removeEventListener("focus", onVisibilityOrFocus);
    };
  }, [simklModalOpen, challenge, pollOnce]);

  if (!simklModalOpen) {
    return null;
  }

  const handleSaveClientId = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!clientIdInput.trim()) return;
    setErrorMsg(null);
    await saveSettings({ simklClientId: clientIdInput.trim() });
    pushToast("info", "Saved Simkl Client ID");
  };

  const handleCopyCode = async () => {
    if (!challenge) return;
    await navigator.clipboard.writeText(challenge.userCode);
    setCopied(true);
    pushToast("info", "Copied Simkl PIN code");
    window.setTimeout(() => setCopied(false), 2000);
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="simkl-modal-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[#09090b]/80 p-4"
      onClick={() => setSimklModalOpen(false)}
    >
      <div
        className="w-full max-w-md overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#27272a] px-5 py-4">
          <h2 id="simkl-modal-title" className="text-[15px] font-semibold text-[#fafafa]">
            Connect Simkl Account
          </h2>
          <button
            type="button"
            onClick={() => setSimklModalOpen(false)}
            aria-label="Close Simkl dialog"
            className="flex h-8 w-8 items-center justify-center rounded-lg text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4 p-5 text-[13px] text-[#a1a1aa]">
          {!simklStatus.hasClientId ? (
            <form onSubmit={(e) => void handleSaveClientId(e)} className="space-y-3">
              <p className="leading-relaxed">
                Enter your Simkl API <code className="font-mono text-[#fafafa]">client_id</code>{" "}
                (from <code className="font-mono text-[#fafafa]">simkl.com/settings/developer</code>
                ) to enable Device/PIN login and two-way syncing.
              </p>
              <input
                type="text"
                required
                value={clientIdInput}
                onChange={(e) => setClientIdInput(e.target.value)}
                placeholder="Paste Simkl Client ID..."
                className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 font-mono text-[12px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
              />
              <button
                type="submit"
                className="h-9 w-full rounded-lg bg-[#6366f1] text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
              >
                Save Client ID & Continue
              </button>
            </form>
          ) : starting ? (
            <div className="flex items-center justify-center gap-2 py-8 text-[#fafafa]">
              <RefreshCw className="h-4 w-4 animate-spin text-indigo-400" />
              <span>Requesting Simkl PIN...</span>
            </div>
          ) : challenge ? (
            <div className="space-y-4 text-center">
              <p>
                Open <span className="font-medium text-[#fafafa]">simkl.com/pin</span> and enter
                this authorization code:
              </p>

              <div className="flex items-center justify-center gap-2 rounded-xl border border-[#27272a] bg-[#09090b] py-4">
                <span className="font-mono text-2xl font-bold tracking-[0.25em] text-[#fafafa]">
                  {challenge.userCode}
                </span>
                <button
                  type="button"
                  onClick={() => void handleCopyCode()}
                  title="Copy PIN code"
                  className="ml-2 flex h-8 w-8 items-center justify-center rounded-md border border-[#27272a] bg-[#18181b] text-[#fafafa] hover:bg-[#1f1f23]"
                >
                  {copied ? (
                    <Check className="h-4 w-4 text-emerald-400" />
                  ) : (
                    <Copy className="h-4 w-4" />
                  )}
                </button>
              </div>

              <button
                type="button"
                onClick={() => void openExternalUrl(challenge.verificationUrl)}
                className="inline-flex h-9 w-full items-center justify-center gap-2 rounded-lg bg-[#6366f1] text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
              >
                <span>Open {challenge.verificationUrl}</span>
                <ExternalLink className="h-3.5 w-3.5" />
              </button>

              <div className="space-y-2.5">
                <p className="flex items-center justify-center gap-2 text-[12px] text-[#71717a]">
                  <RefreshCw className="h-3.5 w-3.5 animate-spin text-indigo-400" />
                  <span>Waiting for authorization in browser...</span>
                </p>
                <button
                  type="button"
                  disabled={checkingNow}
                  onClick={() => void pollOnce(true)}
                  className="inline-flex h-8 items-center justify-center gap-1.5 rounded-lg border border-[#27272a] bg-[#09090b] px-3.5 text-[12px] font-medium text-[#fafafa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] disabled:opacity-60"
                >
                  <RefreshCw className={`h-3 w-3 ${checkingNow ? "animate-spin" : ""}`} />
                  <span>{checkingNow ? "Checking..." : "Check Now"}</span>
                </button>
              </div>
            </div>
          ) : null}

          {errorMsg && (
            <div className="break-words [overflow-wrap:anywhere] rounded-lg border border-red-500/35 bg-red-500/10 p-3 text-[12px] text-red-300">
              {errorMsg}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
