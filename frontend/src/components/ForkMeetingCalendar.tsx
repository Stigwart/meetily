'use client';

// FORK: the calendar event attached to a meeting (F3), shown on the meeting page.
import React, { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { CalendarDays, ChevronDown, ChevronRight } from 'lucide-react';
import { toast } from 'sonner';

interface Person {
  name: string | null;
  email: string | null;
}

interface CalendarEvent {
  id: string;
  account: string;
  title: string;
  start: string;
  end: string;
  all_day: boolean;
  declined: boolean;
  cancelled: boolean;
  description: string | null;
  organiser: Person | null;
  attendees: Person[];
  links: string[];
}

interface MeetingCalendar {
  status: 'pending' | 'matched' | 'none' | 'cleared' | null;
  matched_by: string | null;
  event: CalendarEvent | null;
  conference_url: string | null;
  connected: boolean;
}

const linkButtonClass = 'text-xs text-blue-600 hover:underline disabled:opacity-50';

const clock = (iso: string) => new Date(iso).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
const person = (p: Person) => (p.name && p.email ? `${p.name} <${p.email}>` : p.name || p.email || '');

export function ForkMeetingCalendar({ meetingId }: { meetingId: string }) {
  const [info, setInfo] = useState<MeetingCalendar | null>(null);
  const [open, setOpen] = useState(false);
  const [choices, setChoices] = useState<CalendarEvent[] | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(async () => {
    try {
      setInfo(await invoke<MeetingCalendar>('fork_calendar_for_meeting', { meetingId }));
    } catch (error) {
      console.error('Failed to load calendar details:', error);
    }
  }, [meetingId]);

  useEffect(() => {
    setInfo(null);
    setChoices(null);
    setOpen(false);
    refresh();
    const unlisten = listen<{ meeting_id: string }>('fork-calendar-updated', event => {
      if (event.payload.meeting_id === meetingId) refresh();
    });
    return () => {
      unlisten.then(fn => fn());
    };
  }, [meetingId, refresh]);

  const run = async (action: () => Promise<unknown>, failure: string) => {
    setBusy(true);
    try {
      await action();
      await refresh();
    } catch (error) {
      toast.error(failure, { description: String(error) });
    } finally {
      setBusy(false);
    }
  };

  const showChoices = () =>
    run(async () => {
      setChoices(await invoke<CalendarEvent[]>('fork_calendar_day_events', { meetingId }));
    }, 'Could not read the calendar');

  const pick = (event: CalendarEvent) =>
    run(async () => {
      await invoke('fork_calendar_pick_event', { meetingId, event });
      setChoices(null);
    }, 'Could not attach the event');

  const clear = () =>
    run(async () => {
      await invoke('fork_calendar_clear_event', { meetingId });
      setChoices(null);
    }, 'Could not remove the event');

  const rematch = () =>
    run(() => invoke('fork_calendar_rematch', { meetingId }), 'Could not look for the event');

  if (!info) return null;
  // Nothing to show or do without a connected calendar or an attached event.
  if (!info.event && !info.connected) return null;

  const event = info.event;
  const picker = choices && (
    <div className="mt-2 border rounded-md divide-y bg-white">
      {choices.length === 0 && <div className="p-2 text-xs text-gray-500">No events on that day.</div>}
      {choices.map(choice => (
        <button
          key={`${choice.account}-${choice.id}`}
          className="w-full text-left p-2 hover:bg-gray-50 disabled:opacity-50"
          disabled={busy}
          onClick={() => pick(choice)}
        >
          <div className="text-sm">
            {clock(choice.start)}–{clock(choice.end)} · {choice.title}
            {choice.declined && <span className="text-xs text-gray-500"> (declined)</span>}
          </div>
          <div className="text-xs text-gray-500">{choice.account}</div>
        </button>
      ))}
      <div className="p-2">
        <button className={linkButtonClass} onClick={() => setChoices(null)}>
          Cancel
        </button>
      </div>
    </div>
  );

  return (
    <div className="px-4 py-2 border-b border-gray-200 bg-gray-50 text-sm">
      {event ? (
        <>
          <div className="flex items-center justify-between gap-3">
            <button className="flex items-center gap-2 min-w-0 text-left" onClick={() => setOpen(!open)}>
              {open ? <ChevronDown className="w-4 h-4 shrink-0" /> : <ChevronRight className="w-4 h-4 shrink-0" />}
              <CalendarDays className="w-4 h-4 shrink-0 text-gray-500" />
              <span className="truncate">
                {event.title}
                <span className="text-gray-500">
                  {' '}
                  · {clock(event.start)}–{clock(event.end)}
                  {event.attendees.length > 0 && ` · ${event.attendees.length} invited`}
                </span>
              </span>
            </button>
            <div className="flex shrink-0 gap-3">
              <button className={linkButtonClass} disabled={busy} onClick={showChoices}>
                Change
              </button>
              <button className={linkButtonClass} disabled={busy} onClick={clear}>
                Remove
              </button>
            </div>
          </div>
          {open && (
            <div className="mt-2 ml-6 space-y-1 text-xs text-gray-700">
              {event.organiser && <div>Organiser: {person(event.organiser)}</div>}
              {event.attendees.length > 0 && <div>Invited: {event.attendees.map(person).join('; ')}</div>}
              {info.conference_url && <div className="break-all">Call link: {info.conference_url}</div>}
              {event.description && (
                <div className="whitespace-pre-wrap break-words max-h-40 overflow-y-auto border-l-2 border-gray-300 pl-2">
                  {event.description}
                </div>
              )}
              <div className="text-gray-500">From {event.account}</div>
            </div>
          )}
        </>
      ) : (
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2 text-gray-600">
            <CalendarDays className="w-4 h-4 shrink-0 text-gray-500" />
            {info.status === 'pending'
              ? 'The calendar could not be reached yet – Notewright will try again'
              : info.status === 'cleared'
                ? 'Calendar event removed'
                : 'No calendar event'}
          </div>
          <div className="flex shrink-0 gap-3">
            <button className={linkButtonClass} disabled={busy} onClick={showChoices}>
              Choose event
            </button>
            <button className={linkButtonClass} disabled={busy} onClick={rematch}>
              Find automatically
            </button>
          </div>
        </div>
      )}
      {picker}
    </div>
  );
}
