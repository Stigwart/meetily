'use client';

// FORK: F7 - audio clean-up (Settings -> Storage & Export) and the note shown
// on a meeting whose audio was removed.
import React, { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';

interface LastRun {
  at: string;
  removed: number;
  bytes: number;
}

interface RetentionView {
  settings: { days: number | null; started: boolean; last_run: LastRun | null };
  preview: { recordings: number; bytes: number };
}

const CHOICES = [30, 90, 180, 365];

function size(bytes: number) {
  if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(1)} GB`;
  if (bytes >= 1e6) return `${(bytes / 1e6).toFixed(1)} MB`;
  if (bytes >= 1e3) return `${Math.round(bytes / 1e3)} KB`;
  return `${bytes} bytes`;
}

function recordings(n: number) {
  return `${n} recording${n === 1 ? '' : 's'}`;
}

function day(iso: string) {
  const date = new Date(iso);
  return isNaN(date.getTime())
    ? ''
    : date.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' });
}

export function ForkAudioCleanup() {
  const [view, setView] = useState<RetentionView | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirming, setConfirming] = useState(false);

  const refresh = useCallback(async () => {
    try {
      setView(await invoke<RetentionView>('fork_retention_get'));
    } catch (error) {
      toast.error('Could not load the audio clean-up settings', { description: String(error) });
    }
  }, []);

  useEffect(() => {
    refresh();
  }, [refresh]);

  const setDays = async (days: number | null) => {
    setBusy(true);
    setConfirming(false);
    try {
      setView(await invoke<RetentionView>('fork_retention_set_days', { days }));
    } catch (error) {
      toast.error('Could not save the setting', { description: String(error) });
    } finally {
      setBusy(false);
    }
  };

  const start = async () => {
    if (!confirming) {
      setConfirming(true);
      return;
    }
    setConfirming(false);
    setBusy(true);
    try {
      const report = await invoke<LastRun>('fork_retention_start');
      toast.success(
        report.removed === 0
          ? 'Audio clean-up is on. Nothing was old enough to remove.'
          : `Moved ${recordings(report.removed)} (${size(report.bytes)}) to the Trash.`,
      );
      await refresh();
    } catch (error) {
      toast.error('The audio clean-up failed', { description: String(error) });
    } finally {
      setBusy(false);
    }
  };

  if (!view) return null;
  const { settings, preview } = view;
  const days = settings.days;
  const custom = days !== null && !CHOICES.includes(days);

  return (
    <div className="p-4 border rounded-lg">
      <div className="font-medium">Audio clean-up</div>
      <div className="text-sm text-gray-600 mt-1">
        Moves the audio file of old meetings to the Trash to save space. This is the only copy of the audio.
        Transcripts, summaries, notes and every other file in the meeting&apos;s folder are never removed.
      </div>

      <div className="mt-3 flex flex-wrap items-center gap-2 text-sm">
        <span>Remove audio</span>
        <select
          aria-label="Remove audio after"
          className="h-8 rounded-md border border-gray-300 bg-white px-2"
          disabled={busy}
          value={days === null ? 'never' : String(days)}
          onChange={event => setDays(event.target.value === 'never' ? null : Number(event.target.value))}
        >
          {CHOICES.map(choice => (
            <option key={choice} value={choice}>
              {choice} days after the meeting
            </option>
          ))}
          {custom && <option value={days ?? ''}>{days} days after the meeting</option>}
          <option value="never">Never</option>
        </select>
      </div>

      {days === null && <div className="text-sm text-gray-600 mt-3">Audio is kept until you delete it yourself.</div>}

      {days !== null && !settings.started && (
        <div className="mt-3 rounded-md border border-amber-200 bg-amber-50 p-3 text-sm text-amber-900">
          <div>
            The clean-up has not started yet, so nothing has been removed.{' '}
            {preview.recordings === 0
              ? `Right now no recordings are older than ${days} days.`
              : `Starting it now moves ${recordings(preview.recordings)} (${size(preview.bytes)}) to the Trash.`}{' '}
            After that it runs each time the app opens and once a day.
          </div>
          <div className="mt-2 flex items-center gap-3">
            <Button size="sm" variant="outline" disabled={busy} onClick={start}>
              {busy ? 'Working…' : confirming ? 'Click again to confirm' : 'Start the clean-up'}
            </Button>
            {confirming && (
              <button type="button" className="underline" onClick={() => setConfirming(false)}>
                Cancel
              </button>
            )}
          </div>
        </div>
      )}

      {days !== null && settings.started && (
        <div className="text-sm text-gray-600 mt-3">
          On. Runs each time the app opens and once a day.{' '}
          {preview.recordings > 0 &&
            `Next run: ${recordings(preview.recordings)} (${size(preview.bytes)}) will go to the Trash. `}
          {settings.last_run &&
            `Last run ${day(settings.last_run.at)}: ${
              settings.last_run.removed === 0
                ? 'nothing to remove'
                : `${recordings(settings.last_run.removed)} (${size(settings.last_run.bytes)}) moved to the Trash`
            }.`}
        </div>
      )}
      <div className="text-xs text-gray-500 mt-2">
        Space is freed when you empty the Trash. Each removal is written to the app log.
      </div>
    </div>
  );
}

/** Shown on a meeting whose audio the clean-up has removed. */
export function ForkAudioRemovedNote({ meetingId }: { meetingId?: string }) {
  const [removed, setRemoved] = useState<{ at: string; days: number } | null>(null);

  useEffect(() => {
    setRemoved(null);
    if (!meetingId) return;
    let current = true;
    invoke<{ at: string; days: number } | null>('fork_retention_for_meeting', { meetingId })
      .then(result => current && setRemoved(result))
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [meetingId]);

  if (!removed) return null;
  return (
    <div className="border-b border-gray-200 bg-gray-50 px-4 py-2 text-center text-xs text-gray-600">
      Audio deleted after {removed.days} days ({day(removed.at)}). The transcript and summary are kept.
    </div>
  );
}
