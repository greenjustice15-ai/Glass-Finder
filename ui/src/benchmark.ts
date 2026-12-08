// The built-in benchmark (`GlassFinder.exe --benchmark=<file>`, see
// src-tauri/src/cli.rs). Everything happens inside this window: it types
// into its own search box through the same code path as the keyboard, and
// scrolls its own list. Nothing is sent to other programs.

import { api, type SearchReply } from "./api";
import { ROW_HEIGHT } from "./components/ResultsList";
import { actions, rowCache, useUi } from "./store";
import { visibleRange } from "./virtual";

/** Searches typed letter by letter. */
export const QUERIES = [
  "report",
  "notepad.exe",
  "system32 dll",
  "*.mp3",
  "windows\\fonts",
  "config|setup",
  "photo !jpg",
  "readme",
  "invoice",
  "regex:^read.*\\.md$",
];

/** Shown at the end (system files only, for the README screenshot). */
export const FINAL_QUERY = "windows\\system32\\ *.exe";

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

async function waitFor(pred: () => boolean, timeoutMs: number): Promise<boolean> {
  const end = performance.now() + timeoutMs;
  while (performance.now() < end) {
    if (pred()) return true;
    await sleep(5);
  }
  return pred();
}

function nextFrame(): Promise<number> {
  return new Promise((r) => requestAnimationFrame(r));
}

export interface Stats {
  n: number;
  p50: number;
  p95: number;
  max: number;
  mean: number;
}

export function stats(samples: number[]): Stats {
  const s = [...samples].sort((a, b) => a - b);
  const at = (p: number) => s[Math.min(s.length - 1, Math.max(0, Math.ceil(p * s.length) - 1))] ?? 0;
  const round = (x: number) => Math.round(x * 100) / 100;
  return {
    n: s.length,
    p50: round(at(0.5)),
    p95: round(at(0.95)),
    max: round(s[s.length - 1] ?? 0),
    mean: round(s.reduce((a, b) => a + b, 0) / Math.max(1, s.length)),
  };
}

interface Keystroke {
  text: string;
  latencyMs: number | null;
  searchMs: number;
  sortMs: number;
  refined: boolean;
  count: number;
}

async function typeQuery(query: string): Promise<Keystroke[]> {
  actions.setText("");
  await waitFor(() => useUi.getState().lastReply?.request.text === "", 5000);
  await sleep(300);
  const out: Keystroke[] = [];
  for (let i = 1; i <= query.length; i++) {
    const text = query.slice(0, i);
    const before = useUi.getState().latencies.length;
    actions.setText(text);
    const measured = await waitFor(() => useUi.getState().latencies.length > before, 5000);
    const s = useUi.getState();
    const reply: SearchReply | null = s.lastReply;
    out.push({
      text,
      latencyMs: measured ? s.latencyMs : null,
      searchMs: reply?.searchMs ?? 0,
      sortMs: reply?.sortMs ?? 0,
      refined: reply?.refined ?? false,
      count: reply?.count ?? 0,
    });
    // A quick typist: about 12 characters per second.
    await sleep(80);
  }
  return out;
}

interface ScrollResult {
  frames: Stats;
  over8ms: number;
  over16ms: number;
  placeholderFrames: number;
}

/** Scrolls the list for `frames` frames, moving `step(i)` each frame. */
async function scroll(frames: number, position: (i: number, el: HTMLElement) => number): Promise<ScrollResult> {
  const el = document.querySelector<HTMLElement>("[data-results-scroller]");
  if (!el) throw new Error("no results list");
  el.scrollTop = 0;
  await sleep(500);
  const count = useUi.getState().count;
  const deltas: number[] = [];
  let placeholders = 0;
  let last = await nextFrame();
  for (let i = 0; i < frames; i++) {
    el.scrollTop = position(i, el);
    const t = await nextFrame();
    deltas.push(t - last);
    last = t;
    const r = visibleRange(el.scrollTop, count, ROW_HEIGHT, el.clientHeight);
    if (!rowCache.has(r.first, r.last)) placeholders++;
  }
  return {
    frames: stats(deltas),
    over8ms: deltas.filter((d) => d > 8.5).length,
    over16ms: deltas.filter((d) => d > 17).length,
    placeholderFrames: placeholders,
  };
}

/** Runs the whole benchmark and hands the report to the shell. */
export async function runBenchmark(): Promise<void> {
  const started = performance.now();
  await waitFor(() => useUi.getState().status?.state === "ready", 15 * 60_000);
  const status = useUi.getState().status;
  await sleep(1000);

  const perQuery: { query: string; keystrokes: Keystroke[]; latency: Stats }[] = [];
  const all: number[] = [];
  for (const q of QUERIES) {
    const keystrokes = await typeQuery(q);
    const lat = keystrokes.flatMap((k) => (k.latencyMs === null ? [] : [k.latencyMs]));
    all.push(...lat);
    perQuery.push({ query: q, keystrokes, latency: stats(lat) });
  }

  // Scrolling over every entry (empty search, name order).
  actions.setText("");
  await waitFor(() => useUi.getState().lastReply?.request.text === "", 5000);
  await sleep(500);
  const rows = useUi.getState().count;
  // A steady fast scroll: 20 rows per frame.
  const steady = await scroll(300, (i) => (i + 1) * ROW_HEIGHT * 20);
  // Jumps to far-apart positions every frame (scroll-bar drags).
  const jumps = await scroll(120, (i, el) => ((i * 7919) % 120) / 120 * (el.scrollHeight - el.clientHeight));

  actions.setText(FINAL_QUERY);
  await waitFor(() => useUi.getState().lastReply?.request.text === FINAL_QUERY, 5000);
  await sleep(800);

  const report = {
    userAgent: navigator.userAgent,
    devicePixelRatio: window.devicePixelRatio,
    viewport: { width: window.innerWidth, height: window.innerHeight },
    indexAtStart: status,
    keystrokeToResults: stats(all),
    perQuery,
    scroll: { rows, steady, jumps },
    benchmarkSeconds: Math.round((performance.now() - started) / 100) / 10,
  };
  await api.benchmarkDone(report);
}
