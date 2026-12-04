// FORK: F8 - who said each transcript line ("Me vs Them"). The app tags each
// line as `mic` or `system`; this keeps those tags where the transcript view
// can look them up, without changing how transcripts are stored in the window.
import { useEffect, useSyncExternalStore } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

type Speaker = 'mic' | 'system';

let myName = 'Me';
/// Saved meetings: transcript line id -> speaker.
const byId = new Map<string, Speaker>();
/// The recording in progress: start time (and text) -> speaker.
const live = new Map<string, Speaker>();
let version = 0;
const listeners = new Set<() => void>();

function changed() {
  version += 1;
  listeners.forEach(listener => listener());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

const timeKey = (seconds: number) => seconds.toFixed(3);

function lookup(id: string, seconds: number, text: string): Speaker | undefined {
  return byId.get(id) ?? live.get(`${timeKey(seconds)}|${text.trim()}`) ?? live.get(timeKey(seconds));
}

/** The name to show for a transcript line, or `null` when it is not known. */
export function useForkSpeaker(id: string, seconds: number, text: string): { name: string; me: boolean } | null {
  useSyncExternalStore(subscribe, () => version, () => 0);
  const speaker = lookup(id, seconds, text);
  if (!speaker) return null;
  return speaker === 'mic' ? { name: myName, me: true } : { name: 'Them', me: false };
}

async function loadName() {
  try {
    const settings = await invoke<{ my_name: string }>('fork_speakers_get_settings');
    myName = settings.my_name || 'Me';
    changed();
  } catch (error) {
    console.error('Could not load speaker settings:', error);
  }
}

async function loadMeeting(meetingId: string) {
  try {
    const result = await invoke<{ my_name: string; labels: Record<string, Speaker> }>('fork_speakers_for_meeting', {
      meetingId,
    });
    myName = result.my_name || 'Me';
    Object.entries(result.labels).forEach(([id, speaker]) => byId.set(id, speaker));
    changed();
  } catch (error) {
    console.error('Could not load speaker labels:', error);
  }
}

/** Mount once: follows the recording in progress and the display name. */
export function useForkSpeakerFeed() {
  useEffect(() => {
    loadName();
    const unlisten = [
      listen<{ text: string; audio_start_time: number; speaker?: Speaker }>('transcript-update', event => {
        const { speaker, audio_start_time, text } = event.payload;
        if (!speaker) return;
        live.set(timeKey(audio_start_time), speaker);
        live.set(`${timeKey(audio_start_time)}|${(text ?? '').trim()}`, speaker);
        changed();
      }),
      // Times start again from zero with each recording.
      listen('recording-starting', () => {
        live.clear();
        changed();
      }),
      listen<string>('fork-speakers-changed', () => {
        loadName();
      }),
    ];
    return () => {
      unlisten.forEach(promise => promise.then(stop => stop()));
    };
  }, []);
}

/** Loads the labels of a saved meeting, and again whenever they are rewritten. */
export function useForkMeetingSpeakers(meetingId?: string) {
  useEffect(() => {
    if (!meetingId) return;
    loadMeeting(meetingId);
    const unlisten = listen<string>('fork-speakers-changed', event => {
      if (!event.payload || event.payload === meetingId) loadMeeting(meetingId);
    });
    return () => {
      unlisten.then(stop => stop());
    };
  }, [meetingId]);
}
