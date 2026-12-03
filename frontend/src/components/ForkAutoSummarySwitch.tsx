'use client';

// FORK: the "Auto Summary" switch. The app (not this window) summarises every
// finished meeting in the background, so the setting is stored by the app.
import React, { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { Switch } from '@/components/ui/switch';

export interface ForkTemplateSettings {
  auto_summary: boolean;
  default_template: string;
  per_source: Record<string, string>;
}

export function ForkAutoSummarySwitch() {
  const [settings, setSettings] = useState<ForkTemplateSettings | null>(null);

  useEffect(() => {
    invoke<ForkTemplateSettings>('fork_templates_get_settings')
      .then(setSettings)
      .catch(error => console.error('Could not load template settings:', error));
  }, []);

  const toggle = async (auto_summary: boolean) => {
    if (!settings) return;
    const previous = settings;
    setSettings({ ...settings, auto_summary });
    try {
      setSettings(
        await invoke<ForkTemplateSettings>('fork_templates_set_settings', {
          settings: { ...settings, auto_summary },
        }),
      );
    } catch (error) {
      setSettings(previous);
      toast.error('Could not save the setting', { description: String(error) });
    }
  };

  return (
    <div className="bg-white rounded-lg border border-gray-200 p-6 shadow-sm">
      <div className="flex items-center justify-between">
        <div>
          <h3 className="text-lg font-semibold text-gray-900 mb-2">Auto Summary</h3>
          <p className="text-sm text-gray-600">
            Summarise every meeting in the background when it ends, and save the summary to its folder.
            <br />
            Recordings shorter than one minute are skipped. Choose the template under Settings → Templates.
          </p>
        </div>
        <Switch checked={settings?.auto_summary ?? true} disabled={!settings} onCheckedChange={toggle} />
      </div>
    </div>
  );
}
