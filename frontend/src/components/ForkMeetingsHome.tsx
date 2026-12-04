'use client';

// FORK: UX review (UX-1) - the launch screen: your meetings and one record
// button. The live transcript view takes over while a recording is running.
import React, { useMemo } from 'react';
import { useRouter } from 'next/navigation';
import { Mic, Pencil, Search, Trash2 } from 'lucide-react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { PermissionWarning } from '@/components/PermissionWarning';
import { usePermissionCheck } from '@/hooks/usePermissionCheck';
import { useIsLinux } from '@/hooks/usePlatform';
import { forkGroupMeetings } from '@/lib/forkMeetingList';
import { useForkMeetingActions } from '@/components/ForkMeetingActions';
import { FORK_OPEN_SEARCH } from '@/components/ForkSearchPanel';

export function ForkMeetingsHome() {
  const router = useRouter();
  const { meetings, setCurrentMeeting, handleRecordingToggle } = useSidebar();
  const { checkPermissions, isChecking, hasSystemAudio, hasMicrophone } = usePermissionCheck();
  const isLinux = useIsLinux();
  const groups = useMemo(() => forkGroupMeetings(meetings), [meetings]);
  const { requestRename, requestDelete, dialogs } = useForkMeetingActions(); // FORK: UX-5

  return (
    <div className="w-full overflow-y-auto bg-white">
      <div className="mx-auto w-full max-w-[750px] px-6 pb-16 pt-10">
        <div className="flex items-center gap-3">
          <h1 className="flex-1 text-2xl font-semibold text-gray-900">Meetings</h1>
          <button
            type="button"
            onClick={() => window.dispatchEvent(new Event(FORK_OPEN_SEARCH))}
            className="flex h-9 items-center gap-2 rounded-md border border-gray-200 px-3 text-sm text-gray-700 hover:bg-gray-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
          >
            <Search className="h-4 w-4" aria-hidden="true" />
            Search
            <kbd className="rounded border border-gray-200 bg-gray-50 px-1.5 text-xs text-gray-600">⌘K</kbd>
          </button>
          <button
            type="button"
            onClick={handleRecordingToggle}
            className="flex h-9 items-center gap-2 rounded-md bg-red-500 px-4 text-sm font-medium text-white shadow-sm hover:bg-red-600 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-red-500 focus-visible:ring-offset-2"
          >
            <Mic className="h-4 w-4" aria-hidden="true" />
            Start recording
          </button>
        </div>

        {!isChecking && !isLinux && (
          <div className="mt-4">
            <PermissionWarning
              hasMicrophone={hasMicrophone}
              hasSystemAudio={hasSystemAudio}
              onRecheck={checkPermissions}
              isRechecking={isChecking}
            />
          </div>
        )}

        {groups.length === 0 ? (
          <p className="mt-16 text-center text-sm text-gray-600">
            No meetings yet. Start a recording and it will appear here.
          </p>
        ) : (
          groups.map(group => (
            <section key={group.label} className="mt-8">
              <h2 className="mb-1 text-xs font-semibold uppercase tracking-wide text-gray-500">
                {group.label}
              </h2>
              <ul className="divide-y divide-gray-100 border-y border-gray-100">
                {group.meetings.map(meeting => (
                  <li key={meeting.id} className="group flex items-center hover:bg-gray-50 focus-within:bg-gray-50">
                    <button
                      type="button"
                      onClick={() => {
                        setCurrentMeeting({ id: meeting.id, title: meeting.title });
                        router.push(`/meeting-details?id=${meeting.id}`);
                      }}
                      className="flex min-w-0 flex-1 items-baseline gap-4 px-2 py-3 text-left focus-visible:outline-none"
                    >
                      <span className="w-12 flex-shrink-0 text-sm tabular-nums text-gray-500">
                        {meeting.time ?? ''}
                      </span>
                      <span className="flex-1 text-sm font-medium text-gray-900">{meeting.name}</span>
                    </button>
                    {/* FORK: UX-5 - rename and delete, shown on hover or keyboard focus. */}
                    <div className="flex flex-shrink-0 items-center gap-1 pr-2 text-gray-600 opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100">
                      <button
                        type="button"
                        onClick={() => requestRename({ id: meeting.id, title: meeting.title })}
                        aria-label={`Rename ${meeting.name}`}
                        title="Rename"
                        className="rounded-md p-1.5 hover:bg-blue-50 hover:text-blue-600 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
                      >
                        <Pencil className="h-4 w-4" aria-hidden="true" />
                      </button>
                      <button
                        type="button"
                        onClick={() => requestDelete(meeting.id)}
                        aria-label={`Delete ${meeting.name}`}
                        title="Delete"
                        className="rounded-md p-1.5 hover:bg-red-50 hover:text-red-600 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-red-500"
                      >
                        <Trash2 className="h-4 w-4" aria-hidden="true" />
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            </section>
          ))
        )}
      </div>
      {dialogs}
    </div>
  );
}
