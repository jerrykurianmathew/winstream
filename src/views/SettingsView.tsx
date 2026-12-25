import { openUrl } from "@tauri-apps/plugin-opener";
import {
  Check,
  Copy,
  Download,
  ExternalLink,
  RefreshCw,
  Terminal,
  Trash2,
  Upload,
  User,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import {
  checkForUpdates,
  clearRecentLogs,
  exportDiagnosticsReport,
  exportFullBackup,
  getRecentLogs,
  importFullBackup,
  type LogEntry,
  type UpdateCheckResult,
} from "../lib/features";
import { LANGUAGE_PREFERENCE_OPTIONS } from "../lib/languages";
import { exportReposBackup, parseIpcError } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";
import { useSyncStore } from "../store/useSyncStore";
import type { AspectRatio, AudioPreference, PlayerMode } from "../types/media";

const THRESHOLD_OPTIONS = [75, 80, 85, 90, 95];
const QUALITY_PREF_OPTIONS = [
  { id: "auto", label: "Auto (Highest Available)" },
  { id: "4k", label: "4K / 2160p" },
  { id: "1080p", label: "1080p Full HD" },
  { id: "720p", label: "720p HD" },
  { id: "sd", label: "SD / 480p (Data Saver)" },
];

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
    refreshAll,
    pushToast,
  } = useAppStore();
  const {
    syncSession,
    activeSyncProfile,
    syncStatus,
    setSyncModalOpen,
    syncActiveProfile,
  } = useSyncStore();

  const [mpvPath, setMpvPath] = useState(settings.customMpvPath);
  const [simklClientId, setSimklClientId] = useState(settings.simklClientId);
  const [savingMpv, setSavingMpv] = useState(false);
  const [updateResult, setUpdateResult] = useState<UpdateCheckResult | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [logsOpen, setLogsOpen] = useState(false);
  const [restoringBackup, setRestoringBackup] = useState(false);
  const backupInputRef = useRef<HTMLInputElement | null>(null);

  const loadLogs = async () => {
    try {
      setLogs(await getRecentLogs());
    } catch {
      // Ignore outside Tauri
    }
  };

  const handleCheckUpdates = async () => {
    setCheckingUpdate(true);
    try {
      const res = await checkForUpdates();
      setUpdateResult(res);
      if (res.updateAvailable) {
        pushToast("info", `Update available: ${res.latestVersion}`);
      } else if (!res.error) {
        pushToast("success", `You're on the latest version (${res.currentVersion})`);
      }
    } catch (err: unknown) {
      pushToast(
        "error",
        "Update check failed",
        err instanceof Error ? err.message : String(err)
      );
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleCopyDiagnostics = async () => {
    try {
      const report = await exportDiagnosticsReport();
      await navigator.clipboard.writeText(report);
      pushToast("success", "Copied redacted diagnostics report");
    } catch (err: unknown) {
      pushToast(
        "error",
        "Failed to copy report",
        err instanceof Error ? err.message : String(err)
      );
    }
  };

  const handleExportFullBackup = async () => {
    try {
      const jsonText = await exportFullBackup();
      const blob = new Blob([jsonText], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = "winstream-full-backup.json";
      anchor.click();
      URL.revokeObjectURL(url);
      pushToast("success", "Exported full backup (repos, providers, history, playlists)");
    } catch (err) {
      pushToast("error", "Full backup failed", parseIpcError(err).message);
    }
  };

  const handleRestoreBackupFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    setRestoringBackup(true);
    try {
      const rawJson = await file.text();
      const summary = await importFullBackup(rawJson);
      await refreshAll();
      if (syncSession && activeSyncProfile) {
        void syncActiveProfile();
      }
      const extras: string[] = [];
      if (summary.providersRestored && summary.providersRestored > 0) {
        extras.push(`${summary.providersRestored} provider setting(s)`);
      }
      if (summary.extensionReposRestored && summary.extensionReposRestored > 0) {
        extras.push(`${summary.extensionReposRestored} ext repo(s)`);
      }
      const baseMsg = `${summary.repositoriesRestored} repo(s), ${summary.historyRestored} history, ${summary.playlistsRestored} playlist item(s)`;
      pushToast(
        "success",
        "Backup restored",
        extras.length > 0 ? `${baseMsg}, ${extras.join(", ")}` : baseMsg
      );
    } catch (err) {
      pushToast("error", "Restore failed", parseIpcError(err).message);
    } finally {
      setRestoringBackup(false);
    }
  };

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

      {/* Profiles & Cross-Device Sync (accessible on Android & Desktop) */}
      <div className="flex flex-wrap items-center justify-between gap-4 rounded-xl border border-[#27272a] bg-[#18181b] p-4">
        <div className="flex min-w-0 items-center gap-3">
          {activeSyncProfile ? (
            <span
              className="flex h-9 w-9 shrink-0 items-center justify-center rounded-full text-[13px] font-semibold text-white"
              style={{ backgroundColor: activeSyncProfile.avatar_color }}
            >
              {activeSyncProfile.name.trim().charAt(0).toUpperCase() || "?"}
            </span>
          ) : (
            <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-full border border-[#27272a] bg-[#111114] text-[#a1a1aa]">
              <User className="h-4 w-4" />
            </span>
          )}
          <div className="min-w-0">
            <h2 className="truncate text-[14px] font-semibold text-[#fafafa]">
              {activeSyncProfile
                ? activeSyncProfile.name
                : syncSession
                  ? syncSession.email
                  : "Profiles & Sync"}
            </h2>
            <p className="truncate text-[12px] text-[#a1a1aa]">
              {syncSession
                ? syncStatus === "expired"
                  ? "Session expired — sign in again"
                  : syncStatus === "syncing"
                    ? "Syncing playlists..."
                    : syncStatus === "offline"
                      ? "Offline — changes queued locally"
                      : "Synced across Windows & Android"
                : "Sign in to sync profiles and playlists across devices"}
            </p>
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {syncSession && activeSyncProfile && (
            <button
              type="button"
              disabled={syncStatus === "syncing"}
              onClick={() => void syncActiveProfile()}
              className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${syncStatus === "syncing" ? "animate-spin text-indigo-400" : ""}`}
              />
              <span>Sync Now</span>
            </button>
          )}
          <button
            type="button"
            onClick={() => setSyncModalOpen(true)}
            className="h-8 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
          >
            {syncSession ? "Manage Profiles" : "Sign In"}
          </button>
        </div>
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

          <div className="grid grid-cols-1 gap-3 pt-1 sm:grid-cols-2">
            <label className="space-y-1.5">
              <span className="block text-[12px] font-medium text-[#fafafa]">
                Preferred Stream Quality
              </span>
              <select
                aria-label="Preferred stream quality"
                value={settings.preferredQuality ?? "auto"}
                onChange={(e) => {
                  void saveSettings({ preferredQuality: e.target.value });
                  pushToast("info", `Preferred quality set to ${e.target.value.toUpperCase()}`);
                }}
                className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 text-[12px] text-[#fafafa] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
              >
                {QUALITY_PREF_OPTIONS.map((opt) => (
                  <option key={opt.id} value={opt.id}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </label>

            <div className="flex items-end">
              <label className="flex h-9 w-full cursor-pointer items-center justify-between rounded-lg border border-[#27272a] bg-[#111114] px-3">
                <span className="text-[12px] font-medium text-[#fafafa]">
                  Auto-skip Intro / Recap
                </span>
                <input
                  type="checkbox"
                  checked={Boolean(settings.autoSkipIntro)}
                  onChange={(e) => void saveSettings({ autoSkipIntro: e.target.checked })}
                  className="h-4 w-4 accent-[#6366f1]"
                />
              </label>
            </div>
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
          <div className="flex flex-wrap gap-2">
            <input
              ref={backupInputRef}
              type="file"
              accept=".json,application/json"
              onChange={(e) => void handleRestoreBackupFile(e)}
              className="hidden"
            />
            <button
              type="button"
              disabled={restoringBackup}
              onClick={() => backupInputRef.current?.click()}
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-60"
            >
              <Upload className="h-3.5 w-3.5" />
              <span>{restoringBackup ? "Restoring..." : "Restore Backup"}</span>
            </button>
            <button
              type="button"
              onClick={() => void handleExportRepos()}
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
            >
              <Download className="h-3.5 w-3.5" />
              <span>Export Repos</span>
            </button>
            <button
              type="button"
              onClick={() => void handleExportFullBackup()}
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-indigo-500/40 bg-indigo-500/15 px-3.5 text-[12px] font-medium text-indigo-200 hover:bg-indigo-500/25"
            >
              <Download className="h-3.5 w-3.5" />
              <span>Full Backup</span>
            </button>
          </div>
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

      {/* 5. About & Updates */}
      <div className="space-y-3 rounded-xl border border-[#27272a] bg-[#18181b] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-[15px] font-semibold text-[#fafafa]">About &amp; Updates</h2>
            <p className="text-[12px] text-[#a1a1aa]">
              Check GitHub Releases for newer Windows (.exe) and Android (.apk) builds
            </p>
          </div>
          <button
            type="button"
            disabled={checkingUpdate}
            onClick={() => void handleCheckUpdates()}
            className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-50"
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${checkingUpdate ? "animate-spin text-indigo-400" : ""}`}
            />
            <span>{checkingUpdate ? "Checking..." : "Check for Updates"}</span>
          </button>
        </div>

        {updateResult && (
          <div className="space-y-2 rounded-lg border border-[#27272a] bg-[#09090b] p-3 text-[12px]">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-[#d4d4d8]">
                Installed: <code className="font-mono text-[#fafafa]">v{updateResult.currentVersion}</code>
                {updateResult.latestVersion && (
                  <>
                    {" · "}Latest: <code className="font-mono text-indigo-300">{updateResult.latestVersion}</code>
                  </>
                )}
              </span>
              {updateResult.releaseUrl && (
                <button
                  type="button"
                  onClick={() => void openUrl(updateResult.releaseUrl!)}
                  className="inline-flex items-center gap-1 font-medium text-indigo-400 hover:text-indigo-300"
                >
                  <span>Open Release</span>
                  <ExternalLink className="h-3 w-3" />
                </button>
              )}
            </div>
            {updateResult.error && (
              <p className="text-amber-300">{updateResult.error}</p>
            )}
            {updateResult.releaseNotes && (
              <pre className="max-h-36 overflow-auto whitespace-pre-wrap rounded border border-[#27272a] bg-[#111114] p-2 font-sans text-[11px] text-[#a1a1aa]">
                {updateResult.releaseNotes}
              </pre>
            )}
          </div>
        )}
      </div>

      {/* 6. Diagnostics & Redacted Logs */}
      <div className="space-y-3 rounded-xl border border-[#27272a] bg-[#18181b] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-[15px] font-semibold text-[#fafafa]">Diagnostics &amp; Logs</h2>
            <p className="text-[12px] text-[#a1a1aa]">
              In-memory session logs with tokens and API keys automatically redacted
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => {
                setLogsOpen((prev) => {
                  const next = !prev;
                  if (next) void loadLogs();
                  return next;
                });
              }}
              className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
            >
              <Terminal className="h-3.5 w-3.5 text-indigo-400" />
              <span>{logsOpen ? "Hide Logs" : "View Logs"}</span>
            </button>
            <button
              type="button"
              onClick={() => void handleCopyDiagnostics()}
              className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
            >
              <Copy className="h-3.5 w-3.5" />
              <span>Copy Report</span>
            </button>
            {logsOpen && (
              <button
                type="button"
                onClick={() => {
                  void clearRecentLogs().then(() => setLogs([]));
                }}
                aria-label="Clear logs"
                className="flex h-8 w-8 items-center justify-center rounded-lg border border-[#27272a] bg-[#111114] text-[#71717a] hover:text-rose-400"
              >
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
        </div>

        {logsOpen && (
          <div className="max-h-56 overflow-auto rounded-lg border border-[#27272a] bg-[#09090b] p-3 font-mono text-[11px] leading-relaxed">
            {logs.length === 0 ? (
              <p className="text-[#71717a]">No log entries recorded yet.</p>
            ) : (
              logs.map((entry, idx) => (
                <div key={`${entry.timestamp}-${idx}`} className="flex gap-2">
                  <span className="shrink-0 text-[#52525b]">{entry.timestamp.slice(11, 19)}</span>
                  <span
                    className={`shrink-0 uppercase ${
                      entry.level === "error"
                        ? "text-rose-400"
                        : entry.level === "warn"
                          ? "text-amber-300"
                          : "text-indigo-300"
                    }`}
                  >
                    [{entry.scope}]
                  </span>
                  <span className="break-words text-[#d4d4d8]">{entry.message}</span>
                </div>
              ))
            )}
          </div>
        )}
      </div>
    </section>
  );
}
