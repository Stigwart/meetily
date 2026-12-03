// FORK: F6 - opening a meeting from a search result scrolls the transcript to
// the matching line and flashes it. The search panel calls `forkFocusLine`
// just before it opens the meeting.
import { useEffect, useRef, useSyncExternalStore } from 'react';

let wanted: string | null = null;
const listeners = new Set<() => void>();

/** Ask the transcript view to open at this transcript line (or `null` to cancel). */
export function forkFocusLine(transcriptId: string | null) {
  wanted = transcriptId;
  listeners.forEach(listener => listener());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

interface Options {
  segments: { id: string }[];
  /** Scrolls the virtual list to a row; `null` when the list is not virtualised. */
  scrollToIndex: ((index: number) => void) | null;
  hasMore: boolean;
  isLoadingMore: boolean;
  onLoadMore?: () => void;
}

const FLASH = ['bg-yellow-100', 'rounded-md', 'transition-colors', 'duration-700'];

export function useForkFocusLine({ segments, scrollToIndex, hasMore, isLoadingMore, onLoadMore }: Options) {
  const line = useSyncExternalStore(subscribe, () => wanted, () => null);
  const timers = useRef<ReturnType<typeof setTimeout>[]>([]);

  useEffect(() => () => timers.current.forEach(clearTimeout), []);

  useEffect(() => {
    if (!line || segments.length === 0) return;
    const index = segments.findIndex(segment => segment.id === line);
    if (index < 0) {
      // The line is further down than what has been loaded so far.
      if (hasMore && !isLoadingMore) onLoadMore?.();
      return;
    }
    forkFocusLine(null); // done: do not jump again when the transcript re-renders
    scrollToIndex?.(index);
    const flash = (attempt: number) => {
      const element = document.getElementById(`segment-${line}`);
      if (!element) {
        // The virtual list has not drawn the row yet.
        if (attempt < 10) timers.current.push(setTimeout(() => flash(attempt + 1), 150));
        return;
      }
      if (!scrollToIndex) element.scrollIntoView({ block: 'center' });
      element.classList.add(...FLASH);
      timers.current.push(setTimeout(() => element.classList.remove('bg-yellow-100'), 4000));
    };
    timers.current.push(setTimeout(() => flash(0), 100));
  }, [line, segments, scrollToIndex, hasMore, isLoadingMore, onLoadMore]);
}
