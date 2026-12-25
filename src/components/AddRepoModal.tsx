import { AlertCircle, FileUp, Link2, Sparkles, X } from "lucide-react";
import { useState } from "react";
import { parseIpcError } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";

const SAMPLE_WINSTREAM_REPO = JSON.stringify(
  {
    repoVersion: 1,
    id: "custom-open-streams",
    name: "Custom Open Streams",
    description: "Sample WinStream repository template",
    author: "User",
    items: [
      {
        id: "sample-bbb",
        title: "Big Buck Bunny (Custom Entry)",
        category: "movies",
        streamUrl: "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
        streamType: "hls",
        quality: "1080p",
        aspectRatio: "16:9",
        year: 2008,
        durationLabel: "09:56",
      },
    ],
  },
  null,
  2
);

export function AddRepoModal() {
  const { addRepoModalOpen, setAddRepoModalOpen, addRepositoryByUrl, addRepositoryByJson, pushToast } =
    useAppStore();

  const [tab, setTab] = useState<"url" | "json">("url");
  const [url, setUrl] = useState("");
  const [rawJson, setRawJson] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  if (!addRepoModalOpen) {
    return null;
  }

  const handleClose = () => {
    if (submitting) return;
    setErrorMsg(null);
    setAddRepoModalOpen(false);
  };

  const handleFilePick = async (file: File | undefined) => {
    if (!file) return;
    try {
      const text = await file.text();
      setRawJson(text);
      setErrorMsg(null);
    } catch {
      setErrorMsg("Failed to read selected file");
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);

    if (tab === "url") {
      const trimmed = url.trim();
      if (!/^(https?|stremio):\/\//i.test(trimmed)) {
        setErrorMsg("URL must start with https://, http://, or stremio://");
        return;
      }
      setSubmitting(true);
      try {
        await addRepositoryByUrl(trimmed);
        setUrl("");
        setAddRepoModalOpen(false);
      } catch (err) {
        const msg = parseIpcError(err).message;
        setErrorMsg(msg);
        pushToast("error", "Failed to add source", msg);
      } finally {
        setSubmitting(false);
      }
      return;
    }

    const trimmedContent = rawJson.trim();
    const looksLikeM3u = /^#EXT(M3U|INF)/im.test(trimmedContent);

    if (!looksLikeM3u) {
      let parsedObj: Record<string, unknown> | null = null;
      try {
        const val: unknown = JSON.parse(trimmedContent);
        if (typeof val === "object" && val !== null) {
          parsedObj = val as Record<string, unknown>;
        }
      } catch {
        // Fall through to validateRepoJsonText for crisp syntax error message
      }

      const isKnownForeignJson =
        parsedObj !== null &&
        ("pluginLists" in parsedObj ||
          "manifestVersion" in parsedObj ||
          ("resources" in parsedObj && !("repoVersion" in parsedObj)));

      if (!isKnownForeignJson) {
        const { validateRepoJsonText } = await import("../lib/plugins/schema");
        const checked = validateRepoJsonText(trimmedContent);
        if (!checked.ok) {
          setErrorMsg(checked.error);
          pushToast("error", "Invalid repository JSON", checked.error);
          return;
        }
      }
    }

    setSubmitting(true);
    try {
      await addRepositoryByJson(trimmedContent);
      setRawJson("");
      setAddRepoModalOpen(false);
    } catch (err) {
      const msg = parseIpcError(err).message;
      setErrorMsg(msg);
      pushToast("error", "Failed to add source", msg);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="add-repo-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[#09090b]/80 p-4"
      onClick={handleClose}
    >
      <form
        onSubmit={(e) => void handleSubmit(e)}
        className="w-full max-w-xl overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#27272a] px-5 py-4">
          <h2 id="add-repo-title" className="text-[15px] font-semibold text-[#fafafa]">
            Add Addon, Playlist, or Repository
          </h2>
          <button
            type="button"
            onClick={handleClose}
            aria-label="Close modal"
            className="flex h-8 w-8 items-center justify-center rounded-lg text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4 p-5">
          {/* Source tabs */}
          <div className="flex gap-2 rounded-lg border border-[#27272a] bg-[#111114] p-1">
            <button
              type="button"
              onClick={() => {
                setTab("url");
                setErrorMsg(null);
              }}
              className={`flex h-8 flex-1 items-center justify-center gap-1.5 rounded-md text-[12px] font-medium transition-colors ${
                tab === "url"
                  ? "bg-[#6366f1] text-white"
                  : "text-[#a1a1aa] hover:text-[#fafafa]"
              }`}
            >
              <Link2 className="h-3.5 w-3.5" />
              <span>Remote URL</span>
            </button>
            <button
              type="button"
              onClick={() => {
                setTab("json");
                setErrorMsg(null);
              }}
              className={`flex h-8 flex-1 items-center justify-center gap-1.5 rounded-md text-[12px] font-medium transition-colors ${
                tab === "json"
                  ? "bg-[#6366f1] text-white"
                  : "text-[#a1a1aa] hover:text-[#fafafa]"
              }`}
            >
              <FileUp className="h-3.5 w-3.5" />
              <span>Paste / Import File</span>
            </button>
          </div>

          {tab === "url" ? (
            <div className="space-y-2">
              <label
                htmlFor="repo-url-input"
                className="block text-[12px] font-medium text-[#fafafa]"
              >
                Addon or Playlist URL
              </label>
              <input
                id="repo-url-input"
                type="text"
                required
                value={url}
                onChange={(e) => setUrl(e.target.value)}
                placeholder="https://.../manifest.json, stremio://..., or https://.../playlist.m3u"
                className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 font-mono text-[12px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
              />
              <p className="text-[11px] leading-relaxed text-[#71717a]">
                Supports <span className="text-[#a1a1aa]">Stremio HTTP Addons</span> (
                <code className="font-mono">manifest.json</code> /{" "}
                <code className="font-mono">stremio://</code>),{" "}
                <span className="text-[#a1a1aa]">M3U / M3U8 playlists</span>, and{" "}
                <span className="text-[#a1a1aa]">WinStream JSON</span> (
                <code className="font-mono">repoVersion: 1</code>). CloudStream Android{" "}
                <code className="font-mono">.cs3</code> repos are not supported natively on Windows.
              </p>
            </div>
          ) : (
            <div className="space-y-2.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <label
                  htmlFor="repo-json-textarea"
                  className="text-[12px] font-medium text-[#fafafa]"
                >
                  WinStream JSON or M3U/M3U8 Playlist
                </label>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => {
                      setRawJson(SAMPLE_WINSTREAM_REPO);
                      setErrorMsg(null);
                    }}
                    className="inline-flex h-7 items-center gap-1 rounded-md border border-[#27272a] bg-[#111114] px-2.5 text-[11px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
                  >
                    <Sparkles className="h-3 w-3 text-indigo-400" />
                    <span>Load Sample JSON</span>
                  </button>
                  <label className="inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-md border border-[#27272a] bg-[#111114] px-2.5 text-[11px] font-medium text-[#fafafa] hover:bg-[#1f1f23]">
                    <FileUp className="h-3 w-3" />
                    <span>Import .json / .m3u</span>
                    <input
                      type="file"
                      accept=".json,.m3u,.m3u8,application/json,audio/x-mpegurl"
                      className="hidden"
                      onChange={(e) => void handleFilePick(e.target.files?.[0])}
                    />
                  </label>
                </div>
              </div>
              <textarea
                id="repo-json-textarea"
                rows={8}
                required
                value={rawJson}
                onChange={(e) => setRawJson(e.target.value)}
                placeholder={'{"repoVersion": 1, "id": "my-repo", ...}  OR  #EXTM3U ...'}
                className="w-full rounded-lg border border-[#27272a] bg-[#09090b] p-3 font-mono text-[12px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
              />
            </div>
          )}

          {errorMsg && (
            <div className="flex items-start gap-2 rounded-lg border border-red-500/35 bg-red-500/10 p-3 text-[12px] text-red-300">
              <AlertCircle className="mt-0.5 h-4 w-4 shrink-0 text-red-400" />
              <span className="break-words">{errorMsg}</span>
            </div>
          )}
        </div>

        <div className="flex items-center justify-end gap-2.5 border-t border-[#27272a] bg-[#111114] px-5 py-3.5">
          <button
            type="button"
            disabled={submitting}
            onClick={handleClose}
            className="h-9 rounded-lg border border-[#27272a] bg-[#18181b] px-4 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
          >
            Cancel
          </button>
          <button
            type="submit"
            disabled={submitting}
            className="h-9 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
          >
            {submitting ? "Importing..." : "Add Source"}
          </button>
        </div>
      </form>
    </div>
  );
}
