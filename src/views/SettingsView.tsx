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
  clearMetadataCache,
  clearRecentLogs,
  clearTmdbApiKey,
  exportDiagnosticsReport,
  exportFullBackup,
  getRecentLogs,
  getTmdbConfigStatus,
  importFullBackup,
  saveTmdbApiKey,
  testTmdbApiKey,
  type LogEntry,
  type TmdbConfigStatus,
  type UpdateCheckResult,
} from "../lib/features";
import {
  HOME_PREFS_UPDATED_EVENT,
  clearCachedExtHomeFeeds,
  clearCachedHomeFeeds,
  getHideNsfw,
  setHideNsfw as persistHideNsfw,
} from "../lib/homePreferences";
import {
  extExportCs3Backup,
  extImportCs3Backup,
  notifyExtensionsUpdated,
  type Cs3BackupPayload,
} from "../types/extensions";
import { LANGUAGE_PREFERENCE_OPTIONS } from "../lib/languages";
import { exportReposBackup, parseIpcError, testDnsMode } from "../lib/tauri";
import { useAppActivity, useAppStore } from "../store/useAppStore";
import { useSyncStore } from "../store/useSyncStore";
import type { AspectRatio, AudioPreference, DnsMode, PlayerMode } from "../types/media";

const THRESHOLD_OPTIONS = [75, 80, 85, 90, 95];
const DNS_MODE_OPTIONS: ReadonlyArray<{ id: DnsMode; label: string }> = [
  { id: "system", label: "System DNS (Default)" },
  { id: "cloudflare", label: "Cloudflare (1.1.1.1)" },
  { id: "google", label: "Google (8.8.8.8)" },
];
const QUALITY_PREF_OPTIONS = [
  { id: "auto", label: "Auto (Highest Available)" },
  { id: "4k", label: "4K / 2160p" },
  { id: "1080p", label: "1080p Full HD" },
  { id: "720p", label: "720p HD" },
  { id: "sd", label: "SD / 480p (Data Saver)" },
];
const MANUAL_SKIP_OPTIONS = [60, 75, 85, 90, 120];

export function SettingsView() {
  const {
    settings,
    mpvStatus,
    simklStatus,
    diagnostics,
    saveSettings,
    setMpvDialogOpen,
    setSimklModalOpen,
    syncSimkl,
    disconnectSimkl,
    refreshAll,
    pushToast,
  } = useAppStore();
  const { simklSyncState } = useAppActivity();
  const [hideNsfw, setHideNsfw] = useState<boolean>(() => getHideNsfw());

  useEffect(() => {
    const syncPrefs = () => setHideNsfw(getHideNsfw());
    window.addEventListener(HOME_PREFS_UPDATED_EVENT, syncPrefs);
    return () => window.removeEventListener(HOME_PREFS_UPDATED_EVENT, syncPrefs);
  }, []);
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
  const [clearingCache, setClearingCache] = useState(false);
  const backupInputRef = useRef<HTMLInputElement | null>(null);
  const [tmdbStatus, setTmdbStatus] = useState<TmdbConfigStatus>({
    configured: false,
    source: "none",
    authKind: "none",
  });
  const [tmdbKeyInput, setTmdbKeyInput] = useState("");
  const [tmdbSaving, setTmdbSaving] = useState(false);
  const [tmdbTesting, setTmdbTesting] = useState(false);
  const [tmdbTestNote, setTmdbTestNote] = useState<{ ok: boolean; text: string } | null>(null);
  const [dnsTesting, setDnsTesting] = useState(false);
  const [dnsTestNote, setDnsTestNote] = useState<{ ok: boolean; text: string } | null>(null);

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
      const [rawText, cs3Backup] = await Promise.all([
        exportFullBackup(),
        extExportCs3Backup(),
      ]);
      let jsonText = rawText;
      if (cs3Backup && (cs3Backup.repos.length > 0 || cs3Backup.installed.length > 0)) {
        try {
          const parsed = JSON.parse(rawText) as Record<string, unknown>;
          parsed.cs3Backup = cs3Backup;
          jsonText = JSON.stringify(parsed, null, 2);
        } catch {
          // Keep original backup text if parsing fails
        }
      }
      const blob = new Blob([jsonText], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = "winstream-full-backup.json";
      anchor.click();
      URL.revokeObjectURL(url);
      pushToast(
        "success",
        cs3Backup
          ? "Exported full backup (including CloudStream .cs3 plugins)"
          : "Exported full backup (repos, providers, history, playlists)"
      );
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
      let cs3Summary = { reposRestored: 0, pluginsRestored: 0 };
      try {
        const parsed = JSON.parse(rawJson) as { cs3Backup?: Cs3BackupPayload };
        if (parsed.cs3Backup) {
          cs3Summary = await extImportCs3Backup(parsed.cs3Backup);
          if (cs3Summary.reposRestored > 0 || cs3Summary.pluginsRestored > 0) {
            clearCachedExtHomeFeeds();
            notifyExtensionsUpdated();
          }
        }
      } catch {
        // Ignore optional cs3Backup parse errors
      }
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
      if (cs3Summary.reposRestored > 0) {
        extras.push(`${cs3Summary.reposRestored} CS3 repo(s)`);
      }
      if (cs3Summary.pluginsRestored > 0) {
        extras.push(`${cs3Summary.pluginsRestored} CS3 plugin(s)`);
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

  const handleClearMetadataCache = async () => {
    setClearingCache(true);
    try {
      const res = await clearMetadataCache();
      clearCachedHomeFeeds();
      clearCachedExtHomeFeeds();
      await refreshAll();
      pushToast(
        "success",
        "Cleared metadata & stream caches",
        res.removedDbRows > 0
          ? `Removed ${res.removedDbRows} cached database entries`
          : "All in-memory & feed caches refreshed"
      );
    } catch (err) {
      pushToast("error", "Failed to clear cache", parseIpcError(err).message);
    } finally {
      setClearingCache(false);
    }
  };

  useEffect(() => {
    setMpvPath(settings.customMpvPath);
    setSimklClientId(settings.simklClientId);
  }, [settings]);

  useEffect(() => {
    void getTmdbConfigStatus()
      .then((status) => setTmdbStatus(status))
      .catch(() => {});
  }, []);

  const handleSaveTmdbKey = async (e: React.FormEvent) => {
    e.preventDefault();
    const raw = tmdbKeyInput.trim();
    if (!raw) return;
    setTmdbSaving(true);
    setTmdbTestNote(null);
    try {
      const status = await saveTmdbApiKey(raw);
      setTmdbStatus(status);
      setTmdbKeyInput("");
      pushToast("success", "Saved TMDB API key securely");
    } catch (err) {
      pushToast("error", "Failed to save TMDB key", parseIpcError(err).message);
    } finally {
      setTmdbSaving(false);
    }
  };

  const handleClearTmdbKey = async () => {
    setTmdbSaving(true);
    setTmdbTestNote(null);
    try {
      const status = await clearTmdbApiKey();
      setTmdbStatus(status);
      setTmdbKeyInput("");
      pushToast("info", "Cleared saved TMDB API key");
    } catch (err) {
      pushToast("error", "Failed to clear TMDB key", parseIpcError(err).message);
    } finally {
      setTmdbSaving(false);
    }
  };

  const handleTestTmdbKey = async () => {
    setTmdbTesting(true);
    setTmdbTestNote(null);
    try {
      const res = await testTmdbApiKey(tmdbKeyInput.trim() || undefined);
      setTmdbTestNote({
        ok: res.ok,
        text: res.ok ? `${res.message} · ${res.latencyMs}ms` : res.message,
      });
      pushToast(res.ok ? "success" : "error", res.ok ? "TMDB connected" : "TMDB check failed", res.message);
    } catch (err) {
      const msg = parseIpcError(err).message;
      setTmdbTestNote({ ok: false, text: msg });
      pushToast("error", "TMDB check failed", msg);
    } finally {
      setTmdbTesting(false);
    }
  };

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

  const handleDnsModeChange = async (next: DnsMode) => {
    setDnsTestNote(null);
    const label = DNS_MODE_OPTIONS.find((opt) => opt.id === next)?.label ?? next;
    try {
      await saveSettings({ dnsMode: next });
      pushToast("success", "DNS resolver updated", label);
    } catch (err) {
      pushToast("error", "Failed to update DNS mode", parseIpcError(err).message);
    }
  };

  const handleTestDns = async () => {
    setDnsTesting(true);
    setDnsTestNote(null);
    try {
      const msg = await testDnsMode(settings.dnsMode ?? "system");
      setDnsTestNote({ ok: true, text: msg });
      pushToast("success", "DNS check passed", msg);
    } catch (err) {
      const msg = parseIpcError(err).message;
      setDnsTestNote({ ok: false, text: msg });
      pushToast("error", "DNS check failed", msg);
    } finally {
      setDnsTesting(false);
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

          <div className="grid grid-cols-1 gap-3 pt-1 sm:grid-cols-2">
            <label className="space-y-1.5">
              <span className="block text-[12px] font-medium text-[#fafafa]">
                Manual Skip Intro Step
              </span>
              <select
                aria-label="Manual skip intro seconds"
                value={settings.manualSkipSecs || 85}
                onChange={(e) => {
                  const secs = Number(e.target.value);
                  void saveSettings({ manualSkipSecs: secs });
                  pushToast("info", `Manual skip button set to +${secs}s`);
                }}
                className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 text-[12px] text-[#fafafa] tabular-nums focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
              >
                {MANUAL_SKIP_OPTIONS.map((secs) => (
                  <option key={secs} value={secs}>
                    +{secs} seconds{secs === 85 ? " (Standard Intro)" : ""}
                  </option>
                ))}
              </select>
            </label>
          </div>

          <label className="flex cursor-pointer items-center justify-between gap-3 rounded-lg border border-[#27272a] bg-[#111114] px-3.5 py-2.5">
            <div className="min-w-0">
              <span className="block text-[12px] font-medium text-[#fafafa]">
                Hide NSFW Content
              </span>
              <span className="block text-[11px] text-[#71717a]">
                Filter adult/18+/NSFW titles across Home, Search, and Extensions
              </span>
            </div>
            <input
              type="checkbox"
              checked={hideNsfw}
              onChange={(e) => {
                const checked = e.target.checked;
                setHideNsfw(checked);
                persistHideNsfw(checked);
                pushToast("info", checked ? "NSFW filter enabled" : "NSFW filter disabled");
              }}
              className="h-4 w-4 shrink-0 accent-[#6366f1]"
            />
          </label>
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
              className="h-9 w-full min-w-0 rounded-lg border border-[#27272a] bg-[#09090b] px-3 font-mono text-[12px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35 sm:min-w-[240px] sm:flex-1"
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
            <p className="mt-1.5 break-all font-mono text-[11px] text-[#71717a]">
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

      {/* 3a. Network & DNS-over-HTTPS */}
      <div className="space-y-4 rounded-xl border border-[#27272a] bg-[#18181b] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-[15px] font-semibold text-[#fafafa]">
              Network &amp; DNS-over-HTTPS
            </h2>
            <p className="text-[12px] text-[#a1a1aa]">
              Bypass ISP DNS blocks for stream addons, Nuvio plugins, and embedded playback without
              changing system DNS
            </p>
          </div>
          <span
            className={`inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1 text-[11px] font-semibold ${
              settings.dnsMode === "cloudflare" || settings.dnsMode === "google"
                ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                : "border-[#3f3f46] bg-[#111114] text-[#a1a1aa]"
            }`}
          >
            {settings.dnsMode === "cloudflare"
              ? "DoH Active · 1.1.1.1"
              : settings.dnsMode === "google"
                ? "DoH Active · 8.8.8.8"
                : "System DNS"}
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {DNS_MODE_OPTIONS.map((opt) => {
            const active = (settings.dnsMode ?? "system") === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                onClick={() => void handleDnsModeChange(opt.id)}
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
          <button
            type="button"
            disabled={dnsTesting}
            onClick={() => void handleTestDns()}
            className="h-9 rounded-lg border border-[#27272a] bg-[#111114] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-50"
          >
            {dnsTesting ? "Testing..." : "Test DNS"}
          </button>
        </div>

        {dnsTestNote && (
          <p className={`text-[12px] ${dnsTestNote.ok ? "text-emerald-300" : "text-rose-300"}`}>
            {dnsTestNote.text}
          </p>
        )}

        <p className="text-[11px] text-[#71717a]">
          When DoH is enabled, blocked stream hosts are automatically proxied locally for embedded{" "}
          <code className="font-mono text-[#a1a1aa]">mpv</code> playback. BDIX LAN providers keep
          using system DNS.
        </p>
      </div>

      {/* 3b. Metadata Enrichment (Optional TMDB API Key) */}
      <div className="space-y-4 rounded-xl border border-[#27272a] bg-[#18181b] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-[15px] font-semibold text-[#fafafa]">
              Metadata Enrichment (TMDB)
            </h2>
            <p className="text-[12px] text-[#a1a1aa]">
              Optional free TMDB v3 API key or v4 Read Access Token for richer details, trailers,
              regional search, and Nuvio TMDB ID lookups
            </p>
          </div>
          <span
            className={`inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1 text-[11px] font-semibold ${
              tmdbStatus.configured
                ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                : "border-[#3f3f46] bg-[#111114] text-[#a1a1aa]"
            }`}
          >
            {tmdbStatus.configured
              ? tmdbStatus.source === "env"
                ? "Configured (Env)"
                : "Configured (Keychain)"
              : "Optional · Using Cinemeta"}
          </span>
        </div>

        <form onSubmit={(e) => void handleSaveTmdbKey(e)} className="space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <label htmlFor="tmdb-api-key" className="text-[12px] font-medium text-[#fafafa]">
              TMDB API Key or Bearer Token
            </label>
            <button
              type="button"
              onClick={() => void openUrl("https://www.themoviedb.org/settings/api")}
              className="inline-flex items-center gap-1 text-[11px] font-medium text-indigo-300 hover:text-indigo-200"
            >
              <span>Get free key</span>
              <ExternalLink className="h-3 w-3" />
            </button>
          </div>

          <div className="flex flex-wrap gap-2">
            <input
              id="tmdb-api-key"
              type="password"
              autoComplete="off"
              value={tmdbKeyInput}
              onChange={(e) => setTmdbKeyInput(e.target.value)}
              placeholder={
                tmdbStatus.maskedKey
                  ? `Saved (${tmdbStatus.maskedKey}) — enter new key to replace`
                  : "Paste TMDB v3 API key or v4 Read Access Token..."
              }
              className="h-9 w-full min-w-0 rounded-lg border border-[#27272a] bg-[#09090b] px-3 font-mono text-[12px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none sm:min-w-[240px] sm:flex-1"
            />
            <button
              type="submit"
              disabled={tmdbSaving || !tmdbKeyInput.trim()}
              className="h-9 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-50"
            >
              {tmdbSaving ? "Saving..." : "Save Key"}
            </button>
            <button
              type="button"
              disabled={tmdbTesting || (!tmdbKeyInput.trim() && !tmdbStatus.configured)}
              onClick={() => void handleTestTmdbKey()}
              className="h-9 rounded-lg border border-[#27272a] bg-[#111114] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-50"
            >
              {tmdbTesting ? "Testing..." : "Test Key"}
            </button>
            {tmdbStatus.source === "secretStore" && (
              <button
                type="button"
                disabled={tmdbSaving}
                onClick={() => void handleClearTmdbKey()}
                className="h-9 rounded-lg border border-red-500/35 bg-red-500/10 px-3 text-[12px] font-medium text-red-300 hover:bg-red-500/20 disabled:opacity-50"
              >
                Clear
              </button>
            )}
          </div>

          {tmdbTestNote && (
            <p
              className={`text-[12px] ${
                tmdbTestNote.ok ? "text-emerald-300" : "text-rose-300"
              }`}
            >
              {tmdbTestNote.text}
            </p>
          )}
          <p className="text-[11px] text-[#71717a]">
            Stored securely in your OS Keychain / encrypted SecretStore and excluded from backup
            exports. Falls back automatically to Cinemeta when unset.
          </p>
        </form>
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
              disabled={clearingCache}
              onClick={() => void handleClearMetadataCache()}
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-60"
            >
              <Trash2 className="h-3.5 w-3.5 text-amber-300" />
              <span>{clearingCache ? "Clearing..." : "Clear Cache"}</span>
            </button>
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

        <div className="space-y-2.5 overflow-hidden rounded-lg border border-[#27272a] bg-[#09090b] p-3 text-[12px] text-[#a1a1aa] tabular-nums">
          <div className="flex min-w-0 flex-col gap-0.5 sm:flex-row sm:items-center sm:justify-between sm:gap-4">
            <span className="shrink-0">Database Path</span>
            <span
              title={diagnostics.dbPath || undefined}
              className="min-w-0 break-all font-mono text-[11px] text-[#fafafa] sm:truncate sm:text-right sm:text-[12px]"
            >
              {diagnostics.dbPath || "—"}
            </span>
          </div>
          <div className="flex min-w-0 flex-wrap items-center justify-between gap-x-4 gap-y-0.5">
            <span>Storage Mode</span>
            <span className="shrink-0 text-[#fafafa]">
              {diagnostics.portableMode ? "Portable (data/)" : "Standard AppData"}
            </span>
          </div>
          <div className="flex min-w-0 flex-wrap items-center justify-between gap-x-4 gap-y-0.5">
            <span>Indexed Items / Repositories / History</span>
            <span className="shrink-0 text-[#fafafa]">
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
