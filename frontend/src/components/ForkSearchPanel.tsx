'use client';

// FORK: F6 - the search panel (Cmd+K, or the search box in the sidebar).
// Searches titles, attendees, summaries and transcripts of every meeting.
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { Search, SlidersHorizontal } from 'lucide-react';
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog';
import { VisuallyHidden } from '@/components/ui/visually-hidden';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { forkFocusLine } from '@/hooks/useForkFocusLine';

/** Fire this on `window` to open the panel from anywhere. */
export const FORK_OPEN_SEARCH = 'fork-open-search';

interface Hit {
  meeting_id: string;
  title: string;
  started_at: string;
  source: string;
  has_summary: boolean;
  found_in: 'transcript' | 'summary' | 'attendees' | 'title';
  snippet: string;
  transcript_id: string | null;
  transcript_seconds: number | null;
}

interface SearchResponse {
  hits: Hit[];
  more: boolean;
  mark_start: string;
  mark_end: string;
}

interface Filters {
  from: string;
  to: string;
  source: string;
  summary: '' | 'yes' | 'no';
}

const NO_FILTERS: Filters = { from: '', to: '', source: '', summary: '' };

const SOURCES: Record<string, string> = {
  zoom: 'Zoom',
  'google-meet': 'Google Meet',
  'slack-huddle': 'Slack huddle',
  manual: 'Manual',
  import: 'Imported',
};

const FOUND_IN: Record<Hit['found_in'], string> = {
  transcript: 'Transcript',
  summary: 'Summary',
  attendees: 'Attendees',
  title: 'Title',
};

function plain(text: string, start: string, end: string) {
  return text.split(start).join('').split(end).join('');
}

/** Renders text with the matched words highlighted. */
function Marked({ text, start, end }: { text: string; start: string; end: string }) {
  const parts: React.ReactNode[] = [];
  text.split(start).forEach((chunk, i) => {
    if (i === 0) {
      parts.push(chunk);
      return;
    }
    const [hit, ...rest] = chunk.split(end);
    parts.push(
      <mark key={i} className="bg-yellow-200 text-inherit rounded-sm px-0.5">
        {hit}
      </mark>,
    );
    parts.push(rest.join(''));
  });
  return <>{parts}</>;
}

function when(iso: string) {
  const date = new Date(iso);
  if (isNaN(date.getTime())) return '';
  return date.toLocaleString(undefined, {
    day: 'numeric',
    month: 'short',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

function clock(seconds: number) {
  const total = Math.max(0, Math.floor(seconds));
  const pad = (n: number) => String(n).padStart(2, '0');
  const h = Math.floor(total / 3600);
  return `${h > 0 ? `${h}:` : ''}${pad(Math.floor((total % 3600) / 60))}:${pad(total % 60)}`;
}

export function ForkSearchPanel() {
  const router = useRouter();
  const { setCurrentMeeting } = useSidebar();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [filters, setFilters] = useState<Filters>(NO_FILTERS);
  const [showFilters, setShowFilters] = useState(false);
  const [response, setResponse] = useState<SearchResponse | null>(null);
  const [searching, setSearching] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [selected, setSelected] = useState(0);
  const latest = useRef(0);
  const listRef = useRef<HTMLDivElement>(null);

  // Cmd+K anywhere, or the sidebar search box.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setOpen(current => !current);
      }
    };
    const onOpen = () => setOpen(true);
    window.addEventListener('keydown', onKey);
    window.addEventListener(FORK_OPEN_SEARCH, onOpen);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener(FORK_OPEN_SEARCH, onOpen);
    };
  }, []);

  const filtering = filters.from || filters.to || filters.source || filters.summary;

  useEffect(() => {
    if (!open) return;
    if (!query.trim() && !filtering) {
      latest.current += 1;
      setResponse(null);
      setProblem(null);
      setSearching(false);
      return;
    }
    const request = ++latest.current;
    setSearching(true);
    const timer = setTimeout(async () => {
      try {
        const found = await invoke<SearchResponse>('fork_search', {
          query,
          filters: {
            from: filters.from || null,
            to: filters.to || null,
            source: filters.source || null,
            has_summary: filters.summary === '' ? null : filters.summary === 'yes',
          },
        });
        if (request !== latest.current) return;
        setResponse(found);
        setProblem(null);
        setSelected(0);
      } catch (error) {
        if (request !== latest.current) return;
        setResponse(null);
        setProblem(String(error));
      } finally {
        if (request === latest.current) setSearching(false);
      }
    }, 120);
    return () => clearTimeout(timer);
  }, [open, query, filters, filtering]);

  const go = useCallback(
    (hit: Hit) => {
      if (!response) return;
      setCurrentMeeting({ id: hit.meeting_id, title: plain(hit.title, response.mark_start, response.mark_end) });
      forkFocusLine(hit.found_in === 'transcript' ? hit.transcript_id : null);
      router.push(`/meeting-details?id=${hit.meeting_id}`);
      setOpen(false);
    },
    [response, router, setCurrentMeeting],
  );

  const hits = response?.hits ?? [];

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      if (hits.length === 0) return;
      const next = (selected + (event.key === 'ArrowDown' ? 1 : -1) + hits.length) % hits.length;
      setSelected(next);
      listRef.current?.querySelector(`[data-hit="${next}"]`)?.scrollIntoView({ block: 'nearest' });
    } else if (event.key === 'Enter' && hits[selected]) {
      event.preventDefault();
      go(hits[selected]);
    }
  };

  const fieldClass =
    'h-8 rounded-md border border-gray-200 bg-white px-2 text-sm text-gray-800 focus:outline-none focus:ring-1 focus:ring-blue-500';

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogContent
        className="top-[12%] translate-y-0 max-w-2xl p-0 gap-0 overflow-hidden bg-white [&>button]:hidden"
        onKeyDown={onKeyDown}
      >
        <VisuallyHidden>
          <DialogTitle>Search meetings</DialogTitle>
          <DialogDescription>Search titles, attendees, summaries and transcripts.</DialogDescription>
        </VisuallyHidden>
        <div className="flex items-center gap-2 border-b border-gray-200 px-4 py-3">
          <Search className="h-4 w-4 text-gray-400 shrink-0" />
          <input
            autoFocus
            value={query}
            onChange={event => setQuery(event.target.value)}
            placeholder='Search all meetings… use "quotes" for an exact phrase'
            className="flex-1 bg-transparent text-base text-gray-900 placeholder:text-gray-400 focus:outline-none"
          />
          <button
            type="button"
            aria-label="Filters"
            title="Filters"
            onClick={() => setShowFilters(current => !current)}
            className={`rounded-md p-1.5 ${showFilters || filtering ? 'bg-blue-50 text-blue-700' : 'text-gray-500 hover:bg-gray-100'}`}
          >
            <SlidersHorizontal className="h-4 w-4" />
          </button>
        </div>

        {(showFilters || filtering) && (
          <div className="flex flex-wrap items-center gap-2 border-b border-gray-200 bg-gray-50 px-4 py-2 text-sm text-gray-700">
            <label className="flex items-center gap-1">
              From
              <input
                type="date"
                className={fieldClass}
                value={filters.from}
                max={filters.to || undefined}
                onChange={event => setFilters({ ...filters, from: event.target.value })}
              />
            </label>
            <label className="flex items-center gap-1">
              to
              <input
                type="date"
                className={fieldClass}
                value={filters.to}
                min={filters.from || undefined}
                onChange={event => setFilters({ ...filters, to: event.target.value })}
              />
            </label>
            <select
              aria-label="Source"
              className={fieldClass}
              value={filters.source}
              onChange={event => setFilters({ ...filters, source: event.target.value })}
            >
              <option value="">Any source</option>
              {Object.entries(SOURCES).map(([value, label]) => (
                <option key={value} value={value}>
                  {label}
                </option>
              ))}
            </select>
            <select
              aria-label="Summary"
              className={fieldClass}
              value={filters.summary}
              onChange={event => setFilters({ ...filters, summary: event.target.value as Filters['summary'] })}
            >
              <option value="">With or without summary</option>
              <option value="yes">Has a summary</option>
              <option value="no">No summary</option>
            </select>
            {filtering && (
              <button type="button" className="text-blue-700 underline" onClick={() => setFilters(NO_FILTERS)}>
                Clear
              </button>
            )}
          </div>
        )}

        <div ref={listRef} className="max-h-[55vh] overflow-y-auto">
          {problem && <p className="px-4 py-6 text-sm text-red-700">Search failed: {problem}</p>}
          {!problem && !response && (
            <p className="px-4 py-6 text-sm text-gray-500">
              {searching ? 'Searching…' : 'Type to search titles, attendees, summaries and transcripts.'}
            </p>
          )}
          {!problem && response && hits.length === 0 && (
            <p className="px-4 py-6 text-sm text-gray-500">No meetings found.</p>
          )}
          {response &&
            hits.map((hit, index) => (
              <button
                key={hit.meeting_id}
                type="button"
                data-hit={index}
                onClick={() => go(hit)}
                onMouseMove={() => setSelected(index)}
                className={`block w-full border-b border-gray-100 px-4 py-3 text-left ${index === selected ? 'bg-blue-50' : 'bg-white'}`}
              >
                <div className="flex items-baseline justify-between gap-3">
                  <span className="truncate font-medium text-gray-900">
                    <Marked text={hit.title} start={response.mark_start} end={response.mark_end} />
                  </span>
                  <span className="shrink-0 text-xs text-gray-500">{when(hit.started_at)}</span>
                </div>
                {hit.snippet && (
                  <p className="mt-1 line-clamp-2 text-sm text-gray-700">
                    <Marked text={hit.snippet} start={response.mark_start} end={response.mark_end} />
                  </p>
                )}
                <div className="mt-1 flex gap-2 text-xs text-gray-500">
                  <span>{SOURCES[hit.source] ?? hit.source}</span>
                  {query.trim() && (
                    <span>
                      · Found in: {FOUND_IN[hit.found_in]}
                      {hit.found_in === 'transcript' && hit.transcript_seconds != null
                        ? ` at ${clock(hit.transcript_seconds)}`
                        : ''}
                    </span>
                  )}
                  {hit.has_summary && <span>· Has summary</span>}
                </div>
              </button>
            ))}
        </div>

        <div className="flex justify-between border-t border-gray-200 bg-gray-50 px-4 py-2 text-xs text-gray-500">
          <span>↑ ↓ to move · Enter to open · Esc to close</span>
          <span>
            {response
              ? response.more
                ? `Showing the best ${hits.length} matches`
                : `${hits.length} meeting${hits.length === 1 ? '' : 's'}`
              : ''}
          </span>
        </div>
      </DialogContent>
    </Dialog>
  );
}
