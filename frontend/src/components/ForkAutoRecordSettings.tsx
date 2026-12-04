'use client';

// FORK: Settings -> Auto-record (F2). Every change is saved straight away.
import React, { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { CheckCircle2, XCircle, HelpCircle } from 'lucide-react';
import { toast } from 'sonner';
import { Switch } from '@/components/ui/switch';

interface AutoRecordSettings {
  enabled: boolean;
  ignored_apps: string[];
  start_countdown_secs: number;
  stop_grace_secs: number;
  show_window_on_start: boolean;
  compliance_reminder: boolean;
  stop_manual_after_call: boolean;
}

type Status =
  | { state: 'watching' | 'stopping' | 'recording_manual' }
  | { state: 'starting_in' | 'stopping_in'; app: string; seconds: number }
  | { state: 'starting' | 'recording_auto' | 'recording_kept' | 'skipping'; app: string };

interface Report {
  enabled: boolean;
  status: Status | null;
  chrome_automation: 'unknown' | 'granted' | 'denied';
}

interface Permission {
  id: string;
  name: string;
  why: string;
  state: 'granted' | 'denied' | 'unknown';
}

interface MicApp {
  bundle_id: string;
  name: string | null;
}

const buttonClass =
  'px-3 py-2 text-sm border border-gray-300 rounded-md hover:bg-gray-50 transition-colors disabled:opacity-50';
const quietButtonClass =
  'px-3 py-2 text-sm text-gray-600 rounded-md hover:bg-gray-100 transition-colors disabled:opacity-50';

function describe(report: Report | null): string {
  const status = report?.status;
  if (!report?.enabled || !status) return 'Off';
  switch (status.state) {
    case 'watching':
      return 'Watching for calls';
    case 'starting_in':
      return `${status.app} call detected – recording starts in ${status.seconds}s`;
    case 'starting':
      return `Starting to record the ${status.app} call`;
    case 'recording_auto':
      return `Recording the ${status.app} call`;
    case 'recording_kept':
      return `Recording (you chose to keep recording after the ${status.app} call)`;
    case 'stopping_in':
      return `${status.app} call ended – recording stops in ${status.seconds}s`;
    case 'stopping':
      return 'Stopping the recording';
    case 'recording_manual':
      return 'Paused while your manual recording runs';
    case 'skipping':
      return `Not recording this ${status.app} call (you cancelled)`;
  }
}

export function ForkAutoRecordSettings() {
  const [settings, setSettings] = useState<AutoRecordSettings | null>(null);
  const [defaults, setDefaults] = useState<string[]>([]);
  const [report, setReport] = useState<Report | null>(null);
  const [permissions, setPermissions] = useState<Permission[]>([]);
  const [micApps, setMicApps] = useState<MicApp[]>([]);
  const [saving, setSaving] = useState(false);
  const [newApp, setNewApp] = useState('');

  const refreshPermissions = useCallback(async () => {
    try {
      setPermissions(await invoke<Permission[]>('fork_autorecord_permissions'));
    } catch (error) {
      console.error('Failed to load permissions:', error);
    }
  }, []);

  const refreshMicApps = useCallback(async () => {
    try {
      setMicApps(await invoke<MicApp[]>('fork_autorecord_mic_apps'));
    } catch (error) {
      console.error('Failed to load microphone apps:', error);
    }
  }, []);

  useEffect(() => {
    invoke<AutoRecordSettings>('fork_autorecord_get_settings')
      .then(setSettings)
      .catch(error => toast.error('Could not load auto-record settings', { description: String(error) }));
    invoke<string[]>('fork_autorecord_default_ignored_apps').then(setDefaults).catch(() => {});
    invoke<Report>('fork_autorecord_status').then(setReport).catch(() => {});
    refreshPermissions();
    refreshMicApps();
    const unlisten = listen<Report>('fork-autorecord-status', event => setReport(event.payload));
    // Permissions change outside the app, so look again when the window is used.
    const onFocus = () => {
      refreshPermissions();
      refreshMicApps();
    };
    window.addEventListener('focus', onFocus);
    return () => {
      unlisten.then(fn => fn());
      window.removeEventListener('focus', onFocus);
    };
  }, [refreshPermissions, refreshMicApps]);

  const save = async (changes: Partial<AutoRecordSettings>) => {
    if (!settings) return;
    const previous = settings;
    setSettings({ ...settings, ...changes });
    setSaving(true);
    try {
      setSettings(
        await invoke<AutoRecordSettings>('fork_autorecord_set_settings', { settings: { ...settings, ...changes } }),
      );
    } catch (error) {
      setSettings(previous);
      toast.error('Could not save auto-record settings', { description: String(error) });
    } finally {
      setSaving(false);
    }
  };

  const openPermission = async (id: string) => {
    try {
      await invoke('fork_autorecord_open_permission', { id });
    } catch (error) {
      toast.error('Could not open System Settings', { description: String(error) });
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
  const isIgnored = (bundleId: string) =>
    settings.ignored_apps.some(entry => entry.toLowerCase() === bundleId.toLowerCase());
  const addIgnored = (bundleId: string) => {
    const entry = bundleId.trim();
    if (!entry || isIgnored(entry)) return;
    save({ ignored_apps: [...settings.ignored_apps, entry] });
  };
  const candidates = micApps.filter(app => !isIgnored(app.bundle_id));
  const sameAsDefaults =
    settings.ignored_apps.length === defaults.length && defaults.every(entry => isIgnored(entry));

  const slider = (
    key: 'start_countdown_secs' | 'stop_grace_secs',
    label: string,
    hint: string,
    min: number,
    max: number,
  ) => (
    <div className="py-2">
      <div className="flex items-center justify-between">
        <div className="text-sm font-medium">{label}</div>
        <div className="text-sm text-gray-600">{settings[key]} seconds</div>
      </div>
      <input
        type="range"
        className="w-full"
        min={min}
        max={max}
        step={1}
        value={settings[key]}
        disabled={saving}
        onChange={event => setSettings({ ...settings, [key]: Number(event.target.value) })}
        onMouseUp={() => save({ [key]: settings[key] })}
        onKeyUp={() => save({ [key]: settings[key] })}
        onTouchEnd={() => save({ [key]: settings[key] })}
      />
      <div className="text-xs text-gray-500">{hint}</div>
    </div>
  );

  const toggle = (
    key: 'show_window_on_start' | 'compliance_reminder' | 'stop_manual_after_call',
    label: string,
    hint: string,
  ) => (
    <div className={`flex items-center justify-between p-4 border rounded-lg ${off ? 'opacity-60' : ''}`}>
      <div className="flex-1">
        <div className="font-medium">{label}</div>
        <div className="text-sm text-gray-600">{hint}</div>
      </div>
      <Switch checked={settings[key]} disabled={saving} onCheckedChange={value => save({ [key]: value })} />
    </div>
  );

  return (
    <div className="space-y-6 mt-6">
      <div>
        <h3 className="text-lg font-semibold mb-4">Auto-record</h3>
        <p className="text-sm text-gray-600">
          Starts recording when an app begins using your microphone for a call, and stops when the call ends.
          Everything is detected on this Mac; nothing is sent anywhere.
        </p>
      </div>

      <div className="flex items-center justify-between p-4 border rounded-lg">
        <div className="flex-1">
          <div className="font-medium">Record calls automatically</div>
          <div className="text-sm text-gray-600">
            Works with any calling app, including Zoom, Google Meet and Slack huddles in Chrome.
            <br />
            The menu bar shows a countdown before each start and stop, with Cancel and Keep recording in the menu.
          </div>
          <div className="text-sm mt-2">
            <span className="text-gray-500">Now: </span>
            <span className="font-medium">{describe(report)}</span>
          </div>
        </div>
        <Switch checked={settings.enabled} disabled={saving} onCheckedChange={enabled => save({ enabled })} />
      </div>

      <div className={`p-4 border rounded-lg ${off ? 'opacity-60' : ''}`}>
        <div className="font-medium mb-1">Timing</div>
        {slider(
          'start_countdown_secs',
          'Countdown before recording starts',
          'Time to cancel from the menu bar. 0 starts straight away.',
          0,
          20,
        )}
        {slider(
          'stop_grace_secs',
          'Wait after the call ends',
          'How long the microphone must be free before the stop countdown begins. A further 10-second countdown lets you keep recording.',
          0,
          20,
        )}
      </div>

      <div className={`p-4 border rounded-lg ${off ? 'opacity-60' : ''}`}>
        <div className="font-medium mb-1">Apps that never start a recording</div>
        <div className="text-sm text-gray-600 mb-3">
          Dictation and voice tools use the microphone without being a call. Apps in this list are ignored.
        </div>
        {candidates.length > 0 && (
          <div className="mb-3 p-3 rounded-md bg-gray-50">
            <div className="text-sm font-medium mb-2">Using the microphone right now</div>
            {candidates.map(app => (
              <div key={app.bundle_id} className="flex items-center justify-between gap-3 py-1">
                <div className="text-sm break-all">
                  {app.name ? `${app.name} ` : ''}
                  <span className="text-gray-500 font-mono text-xs">{app.bundle_id}</span>
                </div>
                <button className={buttonClass} disabled={saving} onClick={() => addIgnored(app.bundle_id)}>
                  Ignore this app
                </button>
              </div>
            ))}
          </div>
        )}
        <div className="divide-y">
          {settings.ignored_apps.map(entry => (
            <div key={entry} className="flex items-center justify-between gap-3 py-1">
              <span className="font-mono text-xs break-all">{entry}</span>
              <button
                className={quietButtonClass}
                disabled={saving}
                onClick={() => save({ ignored_apps: settings.ignored_apps.filter(other => other !== entry) })}
              >
                Remove
              </button>
            </div>
          ))}
          {settings.ignored_apps.length === 0 && <div className="text-sm text-gray-500 py-1">No apps ignored.</div>}
        </div>
        <div className="flex flex-wrap items-center gap-2 mt-3">
          <input
            className="flex-1 min-w-[12rem] rounded-md border border-gray-300 px-2 py-2 font-mono text-xs"
            placeholder="App identifier, e.g. com.example.dictation"
            value={newApp}
            spellCheck={false}
            onChange={event => setNewApp(event.target.value)}
            onKeyDown={event => {
              if (event.key === 'Enter') {
                addIgnored(newApp);
                setNewApp('');
              }
            }}
          />
          <button
            className={buttonClass}
            disabled={saving || newApp.trim() === ''}
            onClick={() => {
              addIgnored(newApp);
              setNewApp('');
            }}
          >
            Add
          </button>
          <button className={quietButtonClass} onClick={refreshMicApps}>
            Check microphone now
          </button>
          {!sameAsDefaults && (
            <button className={quietButtonClass} disabled={saving} onClick={() => save({ ignored_apps: defaults })}>
              Reset to defaults
            </button>
          )}
        </div>
      </div>

      {toggle(
        'stop_manual_after_call',
        'Also stop recordings I started myself when the call ends',
        'Off: a recording you start by hand runs until you stop it. On: if you join a call while it is running, it stops when that call ends, after the usual countdown.',
      )}
      {toggle(
        'show_window_on_start',
        'Show Notewright when a recording starts',
        'Off: recording starts quietly in the background and only the menu bar changes.',
      )}
      {toggle(
        'compliance_reminder',
        'Remind me to tell participants',
        'Adds a reminder to the notification shown when an auto-recording starts.',
      )}

      <div className="p-4 border rounded-lg">
        <div className="flex items-center justify-between mb-1">
          <div className="font-medium">Permissions</div>
          <button className={quietButtonClass} onClick={refreshPermissions}>
            Check again
          </button>
        </div>
        <div className="divide-y">
          {permissions.map(permission => (
            <div key={permission.id} className="flex items-start justify-between gap-4 py-3">
              <div className="flex items-start gap-3">
                {permission.state === 'granted' && <CheckCircle2 className="w-5 h-5 text-green-600 shrink-0 mt-0.5" />}
                {permission.state === 'denied' && <XCircle className="w-5 h-5 text-red-600 shrink-0 mt-0.5" />}
                {permission.state === 'unknown' && <HelpCircle className="w-5 h-5 text-gray-400 shrink-0 mt-0.5" />}
                <div>
                  <div className="text-sm font-medium">
                    {permission.name}
                    <span className="ml-2 text-xs font-normal text-gray-500">
                      {permission.state === 'granted'
                        ? 'Allowed'
                        : permission.state === 'denied'
                          ? 'Not allowed'
                          : 'Not checked yet'}
                    </span>
                  </div>
                  <div className="text-xs text-gray-500">{permission.why}</div>
                </div>
              </div>
              <button className={`shrink-0 ${buttonClass}`} onClick={() => openPermission(permission.id)}>
                Open System Settings
              </button>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
