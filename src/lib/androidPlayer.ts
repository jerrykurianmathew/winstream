import type { StreamType } from "../types/media";

export interface AndroidSubtitlePayload {
  url: string;
  label: string;
  lang: string;
}

export interface AndroidSourcePayload {
  url: string;
  label: string;
  quality: string;
  streamType: StreamType | "auto";
  headers?: Record<string, string>;
  subtitles?: AndroidSubtitlePayload[];
}

export interface AndroidEpisodePayload {
  episodeKey: string;
  displayLabel?: string;
  title: string;
  completed: boolean;
  positionSecs: number;
  durationSecs: number;
}

export interface AndroidSkipIntervalPayload {
  label: string;
  startSecs: number;
  endSecs: number;
}

export interface AndroidPlayerPayload {
  title: string;
  episodeKey?: string;
  episodeBadge?: string;
  episodeTitle?: string;
  pluginName: string;
  resumeSecs?: number;
  scrobbleThreshold: number;
  hasNextEpisode: boolean;
  nextEpisodeKey?: string;
  nextEpisodeLabel?: string;
  selectedSourceIndex: number;
  preferredAudioLang: string;
  preferredSubtitleLang: string;
  audioPreference: "sub" | "dub";
  autoSkipIntro?: boolean;
  manualSkipSecs?: number;
  imdbId?: string;
  category?: string;
  seasonNumber?: number;
  episodeNumber?: number;
  skipIntervals?: AndroidSkipIntervalPayload[];
  sources: AndroidSourcePayload[];
  episodes?: AndroidEpisodePayload[];
}

export interface AndroidPlayerResult {
  positionSecs: number;
  durationSecs: number;
  completed: boolean;
  finalEpisodeKey?: string | null;
  nextEpisodeKey?: string | null;
  error?: string | null;
}

export interface AndroidIntermediateProgress {
  episodeKey: string;
  positionSecs: number;
  durationSecs: number;
  completed: boolean;
}

interface WinStreamAndroidBridge {
  isAvailable: () => boolean;
  play: (payloadJson: string) => void;
  deliverEpisodePayload?: (
    requestId: string,
    ok: boolean,
    payloadJson: string
  ) => void;
  openExternal: (url: string, title: string, mimeType: string) => boolean;
  openExternalWithHeaders?: (
    url: string,
    title: string,
    mimeType: string,
    headersJson: string
  ) => boolean;
}

declare global {
  interface Window {
    WinStreamAndroid?: WinStreamAndroidBridge;
    __onAndroidPlayerResult?: (result: AndroidPlayerResult) => void;
    __resolveAndroidEpisodePayload?: (requestId: string, episodeKey: string) => void;
    __onAndroidEpisodeProgress?: (progress: AndroidIntermediateProgress) => void;
    __handleAndroidBack?: () => boolean;
  }
}

export function hasNativeAndroidPlayer(): boolean {
  if (typeof window === "undefined") return false;
  try {
    return Boolean(window.WinStreamAndroid?.isAvailable());
  } catch {
    return false;
  }
}

export function inferAndroidMimeType(
  url: string,
  streamType?: StreamType | "dash" | "auto"
): string {
  const lower = url.toLowerCase();
  if (streamType === "hls" || lower.includes(".m3u8")) return "application/x-mpegURL";
  if (streamType === "dash" || lower.includes(".mpd")) return "application/dash+xml";
  if (lower.includes(".mkv")) return "video/x-matroska";
  if (lower.includes(".webm")) return "video/webm";
  if (lower.includes(".mp4") || lower.includes(".m4v")) return "video/mp4";
  return "video/*";
}

export function launchNativeAndroidPlayer(
  payload: AndroidPlayerPayload
): Promise<AndroidPlayerResult> {
  return new Promise((resolve) => {
    const bridge = window.WinStreamAndroid;
    if (!bridge) {
      resolve({
        positionSecs: 0,
        durationSecs: 0,
        completed: false,
        error: "Native Android player bridge unavailable",
      });
      return;
    }

    let settled = false;
    window.__onAndroidPlayerResult = (result: AndroidPlayerResult) => {
      if (settled) return;
      settled = true;
      window.__onAndroidPlayerResult = undefined;
      resolve(result);
    };

    try {
      bridge.play(JSON.stringify(payload));
    } catch (err) {
      if (!settled) {
        settled = true;
        window.__onAndroidPlayerResult = undefined;
        resolve({
          positionSecs: 0,
          durationSecs: 0,
          completed: false,
          error: err instanceof Error ? err.message : "Failed to start native ExoPlayer",
        });
      }
    }
  });
}

export function openInExternalAndroidPlayer(
  url: string,
  title: string,
  streamType?: StreamType | "dash",
  headers?: Record<string, string>
): boolean {
  if (typeof window === "undefined" || !url.trim()) return false;
  const bridge = window.WinStreamAndroid;
  if (!bridge) return false;
  const mimeType = inferAndroidMimeType(url, streamType);
  try {
    if (
      headers &&
      Object.keys(headers).length > 0 &&
      typeof bridge.openExternalWithHeaders === "function"
    ) {
      return bridge.openExternalWithHeaders(
        url,
        title,
        mimeType,
        JSON.stringify(headers)
      );
    }
    return bridge.openExternal(url, title, mimeType);
  } catch {
    return false;
  }
}
