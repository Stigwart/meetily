'use client';

// FORK: Settings -> Storage & Export (F1). Every change is saved straight away.
import React, { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { FolderOpen, AlertTriangle } from 'lucide-react';
import { toast } from 'sonner';
import { Switch } from '@/components/ui/switch';
import { ForkAudioCleanup } from '@/components/ForkAudioCleanup';

type FolderStructure = 'flat' | 'year' | 'year_month';

interface ExportSettings {
  enabled: boolean;
  root: string;
  structure: FolderStructure;
  export_summary: boolean;
  export_transcript: boolean;
  export_metadata: boolean;
  re_export_on_edit: boolean;
  run_after_enabled: boolean;
  run_after_command: string;
}

interface ExportStatus {
  counts: { meetings: number; exported: number; queued: number; failed: number };
  destination_problem: string | null;
}

interface BackfillReport {
  total: number;
  done: number;
  exported: number;
  failed: number;
  stopped: string | null;
}

const buttonClass =
  'px-3 py-2 text-sm border border-gray-300 rounded-md hover:bg-gray-50 transition-colors disabled:opacity-50';
const quietButtonClass =
  'px-3 py-2 text-sm text-gray-600 rounded-md hover:bg-gray-100 transition-colors disabled:opacity-50';

const STRUCTURES: { value: FolderStructure; label: string; example: string }[] = [
  { value: 'flat', label: 'Flat', example: 'Meetings/031226 1435 Title' },
  { value: 'year', label: 'By year', example: 'Meetings/2026/031226 1435 Title' },
  { value: 'year_month', label: 'By year and month', example: 'Meetings/2026/12/031226 1435 Title' },
];

export function ForkExportSettings() {
  const [settings, setSettings] = useState<ExportSettings | null>(null);
  const [defaultRoot, setDefaultRoot] = useState('');
  const [status, setStatus] = useState<ExportStatus | null>(null);
  const [saving, setSaving] = useState(false);
  const [command, setCommand] = useState('');
  const [backfill, setBackfill] = useState<BackfillReport | null>(null);
  const [backfillRunning, setBackfillRunning] = useState(false);

  const refreshStatus = useCallback(async () => {
    try {
      setStatus(await invoke<ExportStatus>('fork_export_status'));
    } catch (error) {
      console.error('Failed to load export status:', error);
    }
  }, []);

  useEffect(() => {
    invoke<{ settings: ExportSettings; default_root: string }>('fork_export_get_settings')
      .then(view => {
        setSettings(view.settings);
        setCommand(view.settings.run_after_command);
        setDefaultRoot(view.default_root);
      })
      .catch(error => toast.error('Could not load export settings', { description: String(error) }));
    refreshStatus();
  }, [refreshStatus]);

  useEffect(() => {
    const unlistenExport = listen('fork-export', () => refreshStatus());
    const unlistenBackfill = listen<BackfillReport>('fork-export-backfill', event => setBackfill(event.payload));
    return () => {
      unlistenExport.then(fn => fn());
      unlistenBackfill.then(fn => fn());
    };
  }, [refreshStatus]);

  const save = async (changes: Partial<ExportSettings>) => {
    if (!settings) return;
    const previous = settings;
    const next = { ...settings, ...changes };
    setSettings(next);
    setSaving(true);
    try {
      await invoke('fork_export_set_settings', { settings: next });
      refreshStatus();
    } catch (error) {
      setSettings(previous);
      toast.error('Could not save export settings', { description: String(error) });
    } finally {
      setSaving(false);
    }
  };

  const pickFolder = async (key: 'root', title: string) => {
    try {
      const folder = await invoke<string | null>('fork_export_pick_folder', { title });
      if (folder) await save({ [key]: folder });
    } catch (error) {
      toast.error('Could not choose the folder', { description: String(error) });
    }
  };

  const openFolder = async () => {
    try {
      await invoke('fork_export_open_folder');
    } catch (error) {
      toast.error('Could not open the meetings folder', { description: String(error) });
    }
  };

  const runBackfill = async (includeExported: boolean) => {
    setBackfillRunning(true);
    setBackfill(null);
    try {
      const report = await invoke<BackfillReport>('fork_export_backfill', { includeExported });
      setBackfill(report);
      if (report.stopped) {
        toast.warning('Stopped early', { description: report.stopped });
      } else if (report.failed > 0) {
        toast.warning(`Updated ${report.exported} meeting(s), ${report.failed} failed`, {
          description: 'Details are in the app log.',
        });
      } else if (report.total === 0) {
        toast.success('Nothing to do: every meeting is already in the folder');
      } else {
        toast.success(`Updated ${report.exported} meeting(s)`);
      }
    } catch (error) {
      toast.error('Could not update past meetings', { description: String(error) });
    } finally {
      setBackfillRunning(false);
      refreshStatus();
    }
  };

  if (!settings) {
    return (
      <div className="animate-pulse mt-6">
        <div className="h-4 bg-gray-200 rounded w-1/4 mb-4"></div>
        <div className="h-8 bg-gray-200 rounded mb-4"></div>
      </div>
    );
  }

  const off = !settings.enabled;
  const checkbox = (key: 'export_summary' | 'export_transcript' | 'export_metadata', label: string, hint: string) => (
    <label className="flex items-start gap-3 py-1 cursor-pointer">
      <input
        type="checkbox"
        className="mt-1 h-4 w-4"
        checked={settings[key]}
        disabled={saving}
        onChange={event => save({ [key]: event.target.checked })}
      />
      <span>
        <span className="text-sm font-medium">{label}</span>
        <span className="block text-xs text-gray-500">{hint}</span>
      </span>
    </label>
  );

  return (
    <div className="space-y-6 mt-6">
      <div>
        <h3 className="text-lg font-semibold mb-4">Storage &amp; Export</h3>
        <p className="text-sm text-gray-600">
          Every meeting lives in its own folder inside a folder you choose: the summary and transcript as Markdown,
          and a <code>raw</code> folder with the audio and data files. Other tools can pick them up from there.
        </p>
      </div>

      <div className="flex items-center justify-between p-4 border rounded-lg">
        <div className="flex-1">
          <div className="font-medium">Save meetings to the meetings folder</div>
          <div className="text-sm text-gray-600">
            When a recording ends it is moved to its folder with the transcript. The summary is added when it is ready.
            Off: meetings stay inside Notewright&apos;s own data.
          </div>
        </div>
        <Switch checked={settings.enabled} disabled={saving} onCheckedChange={enabled => save({ enabled })} />
      </div>

      {status?.destination_problem && settings.enabled && (
        <div className="flex items-start gap-3 p-4 border border-yellow-300 rounded-lg bg-yellow-50">
          <AlertTriangle className="w-5 h-5 text-yellow-700 shrink-0 mt-0.5" />
          <div className="text-sm text-yellow-800">
            {status.destination_problem}. Meetings are kept safely in Notewright and will be moved there when the folder is back.
          </div>
        </div>
      )}

      <div className={`p-4 border rounded-lg bg-gray-50 ${off ? 'opacity-60' : ''}`}>
        <div className="font-medium mb-2">Meetings folder</div>
        <div className="text-sm text-gray-600 mb-3 break-all">{settings.root}</div>
        <div className="flex flex-wrap items-center gap-2">
          <button className={`flex items-center gap-2 ${buttonClass}`} onClick={openFolder}>
            <FolderOpen className="w-4 h-4" />
            Open meetings folder
          </button>
          <button className={buttonClass} disabled={saving} onClick={() => pickFolder('root', 'Choose the meetings folder')}>
            Change…
          </button>
          {settings.root !== defaultRoot && (
            <button className={quietButtonClass} disabled={saving} onClick={() => save({ root: defaultRoot })}>
              Use default
            </button>
          )}
        </div>
        <div className="text-xs text-gray-500 mt-2">
          Works with Google Drive, iCloud Drive and Dropbox folders. Recording never depends on this folder: if it is unavailable, meetings wait in Notewright and are moved later. After changing it, each meeting moves to the new folder the next time it is updated, or use &quot;Update everything&quot; below.
        </div>
        {status && (
          <div className="text-xs text-gray-500 mt-1">
            {status.counts.exported} of {status.counts.meetings} meetings in the folder
            {status.counts.queued > 0 && ` · ${status.counts.queued} waiting for the folder`}
            {status.counts.failed > 0 && ` · ${status.counts.failed} failed (retried at next launch)`}
          </div>
        )}
      </div>

      <div className={`p-4 border rounded-lg ${off ? 'opacity-60' : ''}`}>
        <div className="text-sm font-medium mb-2">Folder structure</div>
        <div className="space-y-1">
          {STRUCTURES.map(option => (
            <label key={option.value} className="flex items-start gap-3 py-1 cursor-pointer">
              <input
                type="radio"
                name="fork-export-structure"
                className="mt-1 h-4 w-4"
                checked={settings.structure === option.value}
                disabled={saving}
                onChange={() => save({ structure: option.value })}
              />
              <span>
                <span className="text-sm font-medium">{option.label}</span>
                <span className="block text-xs text-gray-500">{option.example}</span>
              </span>
            </label>
          ))}
        </div>
      </div>

      <div className={`p-4 border rounded-lg ${off ? 'opacity-60' : ''}`}>
        <div className="font-medium mb-2">Files to write</div>
        {checkbox('export_summary', 'Summary (Markdown)', 'summary.md')}
        {checkbox('export_transcript', 'Transcript (Markdown)', 'transcript.md')}
        {checkbox('export_metadata', 'Metadata (JSON)', 'raw/meeting.json, for scripts and other tools')}
        <div className="text-xs text-gray-500 mt-2">The audio and the app&apos;s own data files are always kept in the raw folder.</div>
      </div>

      <div className={`flex items-center justify-between p-4 border rounded-lg ${off ? 'opacity-60' : ''}`}>
        <div className="flex-1">
          <div className="font-medium">Update files on edit</div>
          <div className="text-sm text-gray-600">
            Update the files when you edit the title or summary, or regenerate the summary. The folder is renamed when the title changes.
          </div>
        </div>
        <Switch
          checked={settings.re_export_on_edit}
          disabled={saving}
          onCheckedChange={re_export_on_edit => save({ re_export_on_edit })}
        />
      </div>

      <div className={`p-4 border rounded-lg ${off ? 'opacity-60' : ''}`}>
        <div className="font-medium mb-1">Past meetings</div>
        <div className="text-sm text-gray-600 mb-3">
          Moves every meeting that is not in the meetings folder yet.
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button className={buttonClass} disabled={off || backfillRunning} onClick={() => runBackfill(false)}>
            {backfillRunning ? 'Working…' : 'Move past meetings'}
          </button>
          <button className={quietButtonClass} disabled={off || backfillRunning} onClick={() => runBackfill(true)}>
            Update everything
          </button>
        </div>
        {backfill && backfill.total > 0 && (
          <div className="mt-3">
            <div className="h-2 bg-gray-200 rounded">
              <div
                className="h-2 bg-blue-600 rounded transition-all"
                style={{ width: `${Math.round((backfill.done / backfill.total) * 100)}%` }}
              />
            </div>
            <div className="text-xs text-gray-500 mt-1">
              {backfill.done} of {backfill.total} done
              {backfill.failed > 0 && ` · ${backfill.failed} failed`}
            </div>
          </div>
        )}
      </div>

      <div className={`p-4 border rounded-lg ${off ? 'opacity-60' : ''}`}>
        <div className="flex items-center justify-between">
          <div className="flex-1">
            <div className="font-medium">Run after a meeting is saved (advanced)</div>
            <div className="text-sm text-gray-600">
              Runs a shell command each time a meeting folder is written or updated. Available variables: MEETING_DIR, MEETING_JSON, MEETING_ID, MEETING_TITLE. Output goes to the app log.
            </div>
          </div>
          <Switch
            checked={settings.run_after_enabled}
            disabled={saving || (!settings.run_after_enabled && command.trim() === '')}
            onCheckedChange={run_after_enabled => save({ run_after_enabled, run_after_command: command })}
          />
        </div>
        <textarea
          className="mt-3 w-full rounded-md border border-gray-300 p-2 font-mono text-xs"
          rows={2}
          placeholder={'echo "$MEETING_DIR" >> ~/notewright-exports.log'}
          value={command}
          spellCheck={false}
          onChange={event => setCommand(event.target.value)}
          onBlur={() => {
            if (command === settings.run_after_command) return;
            // An empty command also switches the feature off.
            save({ run_after_command: command, run_after_enabled: settings.run_after_enabled && command.trim() !== '' });
          }}
        />
        <div className="text-xs text-gray-500 mt-1">Type the command first, then switch it on.</div>
      </div>

      <ForkAudioCleanup />
    </div>
  );
}
