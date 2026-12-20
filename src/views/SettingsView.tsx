import { Check, Download, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { LANGUAGE_PREFERENCE_OPTIONS } from "../lib/languages";
import { exportReposBackup, parseIpcError } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";
import type { AspectRatio, AudioPreference, PlayerMode } from "../types/media";

const THRESHOLD_OPTIONS = [75, 80, 85, 90, 95];

export function SettingsView() {
  const {
    settings,
    mpvStatus,
    simklStatus,
    simklSyncState,
    diagnostics,
    saveSettings,
    setMpvDialogOpen,
    setSimklModalOpen,
    syncSimkl,
    disconnectSimkl,
    pushToast,
  } = useAppStore();

  const [mpvPath, setMpvPath] = useState(settings.customMpvPath);
  const [simklClientId, setSimklClientId] = useState(settings.simklClientId);
  const [savingMpv, setSavingMpv] = useState(false);

  useEffect(() => {
    setMpvPath(settings.customMpvPath);
    setSimklClientId(settings.simklClientId);
  }, [settings]);

  const handleSaveMpv = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingMpv(true);
    try {
      await saveSettings({ customMpvPath: mpvPath });
      pushToast("success", "Saved mpv path settings");
    } catch (err) {
      pushToast("error", "Failed to save mpv settings", parseIpcError(err).message);
    } finally {
      setSavingMpv(false);
    }
  };

  const handleAspectChange = async (ratio: AspectRatio) => {
    try {
      await saveSettings({ preferredAspectRatio: ratio });
      pushToast("info", `Card layout set to ${ratio}`);
    } catch (err) {
      pushToast("error", "Failed to update aspect ratio", parseIpcError(err).message);
    }
  };

  const handleSaveSimklSettings = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      await saveSettings({ simklClientId });
      pushToast("success", "Saved Simkl Client ID");
    } catch (err) {
      pushToast("error", "Failed to save Simkl settings", parseIpcError(err).message);
    }
  };

  const handleExportRepos = async () => {
    try {
      const jsonText = await exportReposBackup();
      const blob = new Blob([jsonText], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = "winstream-repositories-backup.json";
      anchor.click();
      URL.revokeObjectURL(url);
      pushToast("success", "Exported repository backup JSON");
    } catch (err) {
      pushToast("error", "Export failed", parseIpcError(err).message);
    }
  };

  return (
    <section aria-labelledby="settings-heading" className="max-w-3xl space-y-6">
      <div>
        <h1 id="settings-heading" className="text-[20px] font-semibold text-[#fafafa]">
          Settings
        </h1>
        <p className="mt-0.5 text-[12px] text-[#a1a1aa]">
          Configure external mpv playback, UI density, Simkl syncing, and local SQLite storage
        </p>
      </div>

      {/* 1. Playback Engine & Native mpv Fallback */}
      <form
        onSubmit={(e) => void handleSaveMpv(e)}
        className="space-y-4 rounded-xl border border-[#27272a] bg-[#18181b] p-5"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="text-[15px] font-semibold text-[#fafafa]">
              Playback Engine & mpv Fallback
            </h2>
            <p className="text-[12px] text-[#a1a1aa]">
              Seamless CloudStream-style in-app player by default, with 1-click{" "}
              <code className="font-mono">mpv</code> handoff for MKV / exotic codecs
            </p>
          </div>
          <span
            className={`inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1 text-[11px] font-semibold ${
              mpvStatus.found
                ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                : "border-amber-500/35 bg-amber-500/10 text-amber-300"
            }`}
          >
            {mpvStatus.found ? (
              <>
                <Check className="h-3.5 w-3.5" />
                <span>mpv Ready</span>
              </>
            ) : (
              <span>mpv Missing</span>
            )}
          </span>
        </div>

        <div>
            <span className="mb-1.5 block text-[12px] font-medium text-[#fafafa]">
            Default Player Mode
          </span>
          <div className="flex flex-wrap gap-2.5">
            {(
              [
                { id: "builtin", label: "Built-in In-App Player (Recommended)" },
                { id: "mpv", label: "External mpv Window" },
              ] as { id: PlayerMode; label: string }[]
            ).map((opt) => {
              const active = settings.defaultPlayer === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => {
                    void saveSettings({ defaultPlayer: opt.id });
                    pushToast("info", `Default player set to ${opt.label}`);
                  }}
                  className={`h-9 rounded-lg px-3.5 text-[12px] font-medium transition-colors ${
                    active
                      ? "bg-[#6366f1] text-white"
                      : "border border-[#27272a] bg-[#111114] text-[#a1a1aa] hover:text-[#fafafa]"
                  }`}
                >
                  {opt.label}
                </button>
              );
            })}
          </div>
        </div>

        {/* Audio & Subtitles (Sub / Dub) */}
        <div className="space-y-3 border-t border-[#27272a] pt-4">
          <div>
            <h3 className="text-[13px] font-semibold text-[#fafafa]">
              Audio &amp; Subtitles (Sub / Dub)
            </h3>
            <p className="text-[12px] text-[#a1a1aa]">
              Automatically pick your preferred audio &amp; subtitle tracks and prioritize matching stream sources
            </p>
          </div>

          <div className="flex flex-wrap gap-2.5">
            {(
              [
                { id: "sub", label: "Sub (Original Audio + Subtitles)" },
                { id: "dub", label: "Dub (Preferred Audio Language)" },
              ] as { id: AudioPreference; label: string }[]
            ).map((opt) => {
              const active = settings.audioPreference === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => {
                    void saveSettings({ audioPreference: opt.id });
                    pushToast("info", `Default mode set to ${opt.id.toUpperCase()}`);
                  }}
                  className={`h-9 rounded-lg px-3.5 text-[12px] font-medium transition-colors ${
                    active
                      ? "bg-[#6366f1] text-white"
                      : "border border-[#27272a] bg-[#111114] text-[#a1a1aa] hover:text-[#fafafa]"
                  }`}
                >
                  {opt.label}
                </button>
              );
            })}
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <label className="space-y-1.5">
              <span className="block text-[12px] font-medium text-[#fafafa]">
                Preferred Dub Audio Language
              </span>
              <select
                aria-label="Preferred dub audio language"
                value={settings.preferredAudioLang}
                onChange={(e) => {
                  const next = e.target.value;
                  void saveSettings({ preferredAudioLang: next });
                  pushToast("info", "Updated preferred dub audio language");
                }}
                className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 text-[12px] text-[#fafafa] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
              >
                {LANGUAGE_PREFERENCE_OPTIONS.map((opt) => (
                  <option key={opt.code} value={opt.code}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </label>

            <label className="space-y-1.5">
              <span className="block text-[12px] font-medium text-[#fafafa]">
                Preferred Subtitle Language
              </span>
              <select
                aria-label="Preferred subtitle language"
                value={settings.preferredSubtitleLang}
                onChange={(e) => {
                  const next = e.target.value;
                  void saveSettings({ preferredSubtitleLang: next });
                  pushToast("info", "Updated preferred subtitle language");
                }}
                className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 text-[12px] text-[#fafafa] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
              >
                {LANGUAGE_PREFERENCE_OPTIONS.map((opt) => (
                  <option key={opt.code} value={opt.code}>
                    {opt.label}
                  </option>
                ))}
                <option value="off">Off (Hide Subtitles)</option>
              </select>
            </label>
          </div>
        </div>

        <div>
          <label
            htmlFor="settings-mpv-path"
            className="mb-1.5 block text-[12px] font-medium text-[#fafafa]"
          >
            Custom mpv.exe Path (leave blank to auto-detect on PATH)
          </label>
          <div className="flex flex-wrap gap-2">
            <input
              id="settings-mpv-path"
              type="text"
              value={mpvPath}
              onChange={(e) => setMpvPath(e.target.value)}
              placeholder={mpvStatus.executablePath ?? "C:\\Tools\\mpv\\mpv.exe"}
              className="h-9 min-w-[260px] flex-1 rounded-lg border border-[#27272a] bg-[#09090b] px-3 font-mono text-[12px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
            />
            <button
              type="submit"
              disabled={savingMpv}
              className="h-9 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
            >
              {savingMpv ? "Checking..." : "Save & Check"}
            </button>
            <button
              type="button"
              onClick={() => setMpvDialogOpen(true)}
              className="h-9 rounded-lg border border-[#27272a] bg-[#111114] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
            >
              Setup Guide
            </button>
          </div>
          {mpvStatus.executablePath && (
            <p className="mt-1.5 font-mono text-[11px] text-[#71717a]">
              Detected: {mpvStatus.executablePath}
            </p>
          )}
        </div>
      </form>

      {/* 2. Catalog Card Aspect Ratio */}
      <div className="space-y-3 rounded-xl border border-[#27272a] bg-[#18181b] p-5">
        <div>
          <h2 className="text-[15px] font-semibold text-[#fafafa]">Catalog Grid Appearance</h2>
          <p className="text-[12px] text-[#a1a1aa]">
            Choose aspect-locked poster ratio for Browse, Search, and Library grids
          </p>
        </div>
        <div className="flex gap-2.5">
          {(["16:9", "2:3"] as AspectRatio[]).map((ratio) => {
            const active = settings.preferredAspectRatio === ratio;
            return (
              <button
                key={ratio}
                type="button"
                onClick={() => void handleAspectChange(ratio)}
                className={`h-9 rounded-lg px-4 text-[12px] font-medium transition-colors ${
                  active
                    ? "bg-[#6366f1] text-white"
                    : "border border-[#27272a] bg-[#111114] text-[#a1a1aa] hover:text-[#fafafa]"
                }`}
              >
                {ratio === "16:9" ? "16:9 Landscape" : "2:3 Poster"}
              </button>
            );
          })}
        </div>
      </div>

      {/* 3. Simkl Two-Way Sync */}
      <div className="space-y-4 rounded-xl border border-[#27272a] bg-[#18181b] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-[15px] font-semibold text-[#fafafa]">Simkl Two-Way Sync</h2>
            <p className="text-[12px] text-[#a1a1aa]">
              OAuth token is stored securely in Windows Credential Manager
            </p>
          </div>
          {simklStatus.connected ? (
            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={simklSyncState === "syncing"}
                onClick={() => void syncSimkl()}
                className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${simklSyncState === "syncing" ? "animate-spin text-indigo-400" : ""}`}
                />
                <span>Sync Now</span>
              </button>
              <button
                type="button"
                onClick={() => void disconnectSimkl()}
                className="h-8 rounded-lg border border-red-500/35 bg-red-500/10 px-3 text-[12px] font-medium text-red-300 hover:bg-red-500/20"
              >
                Disconnect
              </button>
            </div>
          ) : (
            <button
              type="button"
              onClick={() => setSimklModalOpen(true)}
              className="h-9 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
            >
              Connect Simkl
            </button>
          )}
        </div>

        <form onSubmit={(e) => void handleSaveSimklSettings(e)} className="space-y-2">
          <label
            htmlFor="simkl-client-id"
            className="block text-[12px] font-medium text-[#fafafa]"
          >
            Simkl API Client ID
          </label>
          <div className="flex gap-2">
            <input
              id="simkl-client-id"
              type="text"
              value={simklClientId}
              onChange={(e) => setSimklClientId(e.target.value)}
              placeholder="Simkl public client_id..."
              className="h-9 flex-1 rounded-lg border border-[#27272a] bg-[#09090b] px-3 font-mono text-[12px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none"
            />
            <button
              type="submit"
              className="h-9 rounded-lg border border-[#27272a] bg-[#111114] px-4 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
            >
              Save ID
            </button>
          </div>
        </form>

        <div className="grid gap-4 pt-1 sm:grid-cols-2">
          <div>
            <label
              htmlFor="scrobble-threshold"
              className="mb-1.5 block text-[12px] font-medium text-[#fafafa]"
            >
              Scrobble Auto-Complete Threshold
            </label>
            <select
              id="scrobble-threshold"
              value={settings.scrobbleThreshold}
              onChange={(e) =>
                void saveSettings({ scrobbleThreshold: Number(e.target.value) })
              }
              className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 text-[12px] text-[#fafafa] tabular-nums"
            >
              {THRESHOLD_OPTIONS.map((pct) => (
                <option key={pct} value={pct}>
                  {pct}% watched
                </option>
              ))}
            </select>
          </div>

          <div className="flex items-end">
            <label className="flex h-9 w-full cursor-pointer items-center justify-between rounded-lg border border-[#27272a] bg-[#111114] px-3">
              <span className="text-[12px] font-medium text-[#fafafa]">
                Auto-sync Simkl on startup
              </span>
              <input
                type="checkbox"
                checked={settings.autoSyncSimkl}
                onChange={(e) => void saveSettings({ autoSyncSimkl: e.target.checked })}
                className="h-4 w-4 accent-[#6366f1]"
              />
            </label>
          </div>
        </div>

        {simklStatus.queuedCount > 0 && (
          <p className="text-[12px] text-amber-300 tabular-nums">
            {simklStatus.queuedCount} offline Simkl update(s) queued for next sync.
          </p>
        )}
      </div>

      {/* 4. Local SQLite Storage Diagnostics & Export */}
      <div className="space-y-3 rounded-xl border border-[#27272a] bg-[#18181b] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-[15px] font-semibold text-[#fafafa]">Local Storage & Backup</h2>
            <p className="text-[12px] text-[#a1a1aa]">
              Offline-first SQLite WAL + FTS5 catalog storage
            </p>
          </div>
          <button
            type="button"
            onClick={() => void handleExportRepos()}
            className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
          >
            <Download className="h-3.5 w-3.5" />
            <span>Export Repos Backup</span>
          </button>
        </div>

        <div className="grid gap-2 rounded-lg border border-[#27272a] bg-[#09090b] p-3 text-[12px] text-[#a1a1aa] tabular-nums">
          <div className="flex justify-between gap-4">
            <span>Database Path</span>
            <span className="truncate font-mono text-[#fafafa]">{diagnostics.dbPath || "—"}</span>
          </div>
          <div className="flex justify-between gap-4">
            <span>Storage Mode</span>
            <span className="text-[#fafafa]">
              {diagnostics.portableMode ? "Portable (data/)" : "Standard AppData"}
            </span>
          </div>
          <div className="flex justify-between gap-4">
            <span>Indexed Items / Repositories / History</span>
            <span className="text-[#fafafa]">
              {diagnostics.catalogCount} / {diagnostics.repoCount} / {diagnostics.historyCount}
            </span>
          </div>
        </div>
      </div>
    </section>
  );
}
