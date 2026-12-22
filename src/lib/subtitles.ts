import type { MpvChapterInfo } from "../types/media";
import type { SkipInterval } from "./features";

export function convertSrtToVtt(raw: string): string {
  const normalized = raw.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n").trim();
  if (normalized.startsWith("WEBVTT")) {
    return normalized;
  }
  const body = normalized.replace(
    /(\d{2}:\d{2}:\d{2}),(\d{3})\s*-->\s*(\d{2}:\d{2}:\d{2}),(\d{3})/g,
    "$1.$2 --> $3.$4"
  );
  return `WEBVTT\n\n${body}\n`;
}

export function extractChapterSkipIntervals(
  chapters: MpvChapterInfo[] | undefined,
  durationSecs: number
): SkipInterval[] {
  if (!chapters || chapters.length === 0) return [];
  const intervals: SkipInterval[] = [];
  for (let i = 0; i < chapters.length; i++) {
    const ch = chapters[i];
    if (!ch) continue;
    const title = ch.title.trim().toLowerCase();
    const start = ch.timeSecs;
    const nextStart = chapters[i + 1]?.timeSecs ?? durationSecs;
    if (!Number.isFinite(start) || !Number.isFinite(nextStart) || nextStart <= start + 5) {
      continue;
    }
    const span = nextStart - start;
    if (span > 240) continue; // Ignore normal acts/episodes

    if (/\b(op|opening|intro|theme)\b/.test(title)) {
      intervals.push({ kind: "op", label: "Skip Intro", startSecs: start, endSecs: nextStart });
    } else if (/\b(ed|ending|outro|credits)\b/.test(title)) {
      intervals.push({ kind: "ed", label: "Skip Outro", startSecs: start, endSecs: nextStart });
    } else if (/\brecap\b/.test(title)) {
      intervals.push({ kind: "recap", label: "Skip Recap", startSecs: start, endSecs: nextStart });
    }
  }
  return intervals;
}
