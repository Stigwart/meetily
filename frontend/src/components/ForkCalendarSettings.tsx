'use client';

// FORK: Settings -> Calendar (F3). Google Calendar, read-only.
import React, { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { AlertTriangle, CheckCircle2 } from 'lucide-react';
import { toast } from 'sonner';

interface Account {
  email: string;
  needs_sign_in: boolean;
}

interface CalendarStatus {
  client_saved: boolean;
  client_id: string | null;
  accounts: Account[];
}

const buttonClass =
  'px-3 py-2 text-sm border border-gray-300 rounded-md hover:bg-gray-50 transition-colors disabled:opacity-50';
const primaryButtonClass =
  'px-3 py-2 text-sm rounded-md bg-blue-600 text-white hover:bg-blue-700 transition-colors disabled:opacity-50';
const quietButtonClass =
  'px-3 py-2 text-sm text-gray-600 rounded-md hover:bg-gray-100 transition-colors disabled:opacity-50';

export function ForkCalendarSettings() {
  const [status, setStatus] = useState<CalendarStatus | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [editingClient, setEditingClient] = useState(false);
  const [clientId, setClientId] = useState('');
  const [clientSecret, setClientSecret] = useState('');
  const [busy, setBusy] = useState(false);
  const [connecting, setConnecting] = useState(false);

  const refresh = useCallback(async () => {
    try {
      setStatus(await invoke<CalendarStatus>('fork_calendar_status'));
      setLoadError(null);
    } catch (error) {
      setLoadError(String(error));
    }
  }, []);

  useEffect(() => {
    refresh();
  }, [refresh]);

  const saveClient = async () => {
    setBusy(true);
    try {
      await invoke('fork_calendar_set_client', { clientId, clientSecret });
      setClientId('');
      setClientSecret('');
      setEditingClient(false);
      toast.success('Google client details saved in your Keychain');
      await refresh();
    } catch (error) {
      toast.error('Could not save the client details', { description: String(error) });
    } finally {
      setBusy(false);
    }
  };

  const connect = async () => {
    setConnecting(true);
    try {
      const account = await invoke<Account>('fork_calendar_connect');
      toast.success(`Connected ${account.email}`);
    } catch (error) {
      toast.error('Google Calendar was not connected', { description: String(error) });
    } finally {
      setConnecting(false);
      refresh();
    }
  };

  const disconnect = async (email: string) => {
    setBusy(true);
    try {
      await invoke('fork_calendar_disconnect', { email });
      toast.success(`Disconnected ${email}`);
    } catch (error) {
      toast.error('Could not disconnect', { description: String(error) });
    } finally {
      setBusy(false);
      refresh();
    }
  };

  if (loadError) {
    return (
      <div className="mt-6 flex items-start gap-3 p-4 border border-yellow-300 rounded-lg bg-yellow-50">
        <AlertTriangle className="w-5 h-5 text-yellow-700 shrink-0 mt-0.5" />
        <div className="text-sm text-yellow-800">
          Could not read the calendar settings: {loadError}
          <div className="mt-2">
            <button className={buttonClass} onClick={refresh}>
              Try again
            </button>
          </div>
        </div>
      </div>
    );
  }

  if (!status) {
    return (
      <div className="animate-pulse mt-6">
        <div className="h-4 bg-gray-200 rounded w-1/4 mb-4"></div>
        <div className="h-8 bg-gray-200 rounded mb-4"></div>
      </div>
    );
  }

  const showClientForm = !status.client_saved || editingClient;

  return (
    <div className="space-y-6 mt-6">
      <div>
        <h3 className="text-lg font-semibold mb-4">Calendar</h3>
        <p className="text-sm text-gray-600">
          Notewright reads your Google Calendar (read-only) to name each meeting and add its attendees and agenda.
          It never changes your calendar.
        </p>
      </div>

      <div className="p-4 border rounded-lg">
        <div className="font-medium mb-1">Step 1 – Google client details</div>
        <div className="text-sm text-gray-600 mb-3">
          The client ID and secret from your own Google Cloud project. They are stored in your Mac&apos;s Keychain.
        </div>
        {showClientForm ? (
          <div className="space-y-2">
            <input
              className="w-full rounded-md border border-gray-300 px-2 py-2 font-mono text-xs"
              placeholder="Client ID (ends with .apps.googleusercontent.com)"
              value={clientId}
              spellCheck={false}
              autoComplete="off"
              onChange={event => setClientId(event.target.value)}
            />
            <input
              type="password"
              className="w-full rounded-md border border-gray-300 px-2 py-2 font-mono text-xs"
              placeholder="Client secret"
              value={clientSecret}
              spellCheck={false}
              autoComplete="off"
              onChange={event => setClientSecret(event.target.value)}
            />
            <div className="flex gap-2">
              <button
                className={primaryButtonClass}
                disabled={busy || clientId.trim() === '' || clientSecret.trim() === ''}
                onClick={saveClient}
              >
                Save
              </button>
              {status.client_saved && (
                <button className={quietButtonClass} onClick={() => setEditingClient(false)}>
                  Cancel
                </button>
              )}
            </div>
          </div>
        ) : (
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-start gap-2 min-w-0">
              <CheckCircle2 className="w-5 h-5 text-green-600 shrink-0 mt-0.5" />
              <div className="min-w-0">
                <div className="text-sm">Saved</div>
                <div className="font-mono text-xs text-gray-500 break-all">{status.client_id}</div>
              </div>
            </div>
            <button className={`shrink-0 ${buttonClass}`} onClick={() => setEditingClient(true)}>
              Replace…
            </button>
          </div>
        )}
      </div>

      <div className={`p-4 border rounded-lg ${status.client_saved ? '' : 'opacity-60'}`}>
        <div className="font-medium mb-1">Step 2 – Google accounts</div>
        <div className="text-sm text-gray-600 mb-3">
          Connect each account whose calendar you use (for example personal and work). The main calendar of every
          connected account is searched.
        </div>
        <div className="divide-y">
          {status.accounts.map(account => (
            <div key={account.email} className="flex items-center justify-between gap-3 py-2">
              <div className="min-w-0">
                <div className="text-sm break-all">{account.email}</div>
                {account.needs_sign_in ? (
                  <div className="text-xs text-red-600">Signed out by Google – connect this account again</div>
                ) : (
                  <div className="text-xs text-green-700">Connected</div>
                )}
              </div>
              <button className={`shrink-0 ${quietButtonClass}`} disabled={busy} onClick={() => disconnect(account.email)}>
                Disconnect
              </button>
            </div>
          ))}
          {status.accounts.length === 0 && <div className="text-sm text-gray-500 py-2">No accounts connected.</div>}
        </div>
        <div className="mt-3">
          <button className={primaryButtonClass} disabled={!status.client_saved || connecting} onClick={connect}>
            {connecting ? 'Waiting for sign-in in your browser…' : 'Connect a Google account'}
          </button>
        </div>
        <div className="text-xs text-gray-500 mt-2">
          Your browser opens Google&apos;s sign-in page. If it says &quot;Google hasn&apos;t verified this app&quot;, choose
          Advanced, then continue – the app is your own.
        </div>
      </div>

      <div className="p-4 border rounded-lg bg-gray-50 text-sm text-gray-600 space-y-2">
        <div className="font-medium text-gray-900">Good to know</div>
        <div>
          Add <span className="font-mono">#norecord</span> to an event&apos;s title or description and auto-record will
          skip that call. If the calendar cannot be reached, auto-record also skips the call and tells you.
        </div>
        <div>
          Attendees and the agenda are given to the AI summary. With a cloud AI model they are sent to that provider;
          with a local model nothing leaves this Mac.
        </div>
        <div>Declined and all-day events are ignored.</div>
      </div>
    </div>
  );
}
