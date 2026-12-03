'use client';

// FORK: F8 - "Me vs Them": the label shown on transcript lines, the feed that
// keeps it current, and the settings card.
import React, { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { Switch } from '@/components/ui/switch';
import { Input } from '@/components/ui/input';
import { useForkSpeaker, useForkSpeakerFeed } from '@/lib/forkSpeakers';

/** Mounted once in the app layout. */
export function ForkSpeakerFeed() {
  useForkSpeakerFeed();
  return null;
}

/** "Stuart" / "Them" in front of a transcript line; nothing when unknown. */
export function ForkSpeakerLabel({ id, seconds, text }: { id: string; seconds: number; text: string }) {
  const speaker = useForkSpeaker(id, seconds, text);
  if (!speaker) return null;
  return (
    <span className={`mr-2 text-sm font-semibold ${speaker.me ? 'text-blue-700' : 'text-emerald-700'}`}>
      {speaker.name}
    </span>
  );
}

interface SpeakerSettings {
  enabled: boolean;
  my_name: string;
}

export function ForkSpeakerSettings() {
  const [settings, setSettings] = useState<SpeakerSettings | null>(null);
  const [name, setName] = useState('');

  useEffect(() => {
    invoke<SpeakerSettings>('fork_speakers_get_settings')
      .then(loaded => {
        setSettings(loaded);
        setName(loaded.my_name);
      })
      .catch(error => console.error('Could not load speaker settings:', error));
  }, []);

  const save = async (changes: Partial<SpeakerSettings>) => {
    if (!settings) return;
    const previous = settings;
    setSettings({ ...settings, ...changes });
    try {
      const saved = await invoke<SpeakerSettings>('fork_speakers_set_settings', {
        settings: { ...settings, ...changes },
      });
      setSettings(saved);
      setName(saved.my_name);
    } catch (error) {
      setSettings(previous);
      toast.error('Could not save the setting', { description: String(error) });
    }
  };

  if (!settings) return null;
  return (
    <div className="p-4 border rounded-lg">
      <div className="flex items-center justify-between">
        <div className="flex-1 pr-4">
          <div className="font-medium">Label who is speaking (Me vs Them)</div>
          <div className="text-sm text-gray-600">
            Transcribes your microphone and the call&apos;s audio separately, so each line says whether you or
            someone else said it. The audio file keeps you on the left channel and them on the right. Works best
            with headphones: on laptop speakers the call leaks into your microphone, and repeated lines are removed
            automatically. Turn off to go back to one mixed transcript without labels. Applies from the next
            recording.
          </div>
        </div>
        <Switch checked={settings.enabled} onCheckedChange={enabled => save({ enabled })} />
      </div>
      <div className="mt-3 flex items-center gap-2 text-sm">
        <span>Show my lines as</span>
        <Input
          className="h-8 w-48"
          value={name}
          maxLength={40}
          placeholder="Me"
          onChange={event => setName(event.target.value)}
          onBlur={() => name !== settings.my_name && save({ my_name: name })}
          onKeyDown={event => event.key === 'Enter' && (event.target as HTMLInputElement).blur()}
        />
      </div>
    </div>
  );
}
