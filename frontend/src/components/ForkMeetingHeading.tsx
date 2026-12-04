'use client';

// FORK: UX review - the name and date of the meeting being viewed, with
// Rename and Delete (UX-5).
import React from 'react';
import { Pencil, Trash2 } from 'lucide-react';
import { forkListMeeting } from '@/lib/forkMeetingList';
import { useForkMeetingActions } from '@/components/ForkMeetingActions';

interface Props {
  meetingId: string;
  title: string;
  onRenamed: (title: string) => void;
}

const ACTION =
  'flex items-center gap-1.5 rounded-md px-2 py-1 text-sm text-gray-700 focus-visible:outline-none focus-visible:ring-2';

export function ForkMeetingHeading({ meetingId, title, onRenamed }: Props) {
  const { requestRename, requestDelete, dialogs } = useForkMeetingActions({
    onRenamed: (_id, newTitle) => onRenamed(newTitle),
  });
  if (!title) return null;
  const meeting = forkListMeeting({ id: meetingId, title });
  const date = meeting.day?.toLocaleDateString(undefined, {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    year: 'numeric',
  });
  return (
    <header className="flex flex-shrink-0 items-center gap-3 border-b border-gray-200 bg-white px-6 py-3">
      <h1 className="min-w-0 truncate text-lg font-semibold text-gray-900" title={meeting.name}>
        {meeting.name}
      </h1>
      {date && (
        <span className="flex-shrink-0 text-sm text-gray-600">
          {date} · {meeting.time}
        </span>
      )}
      <div className="ml-auto flex flex-shrink-0 items-center gap-1">
        <button
          type="button"
          onClick={() => requestRename({ id: meetingId, title })}
          className={`${ACTION} hover:bg-gray-100 focus-visible:ring-blue-500`}
        >
          <Pencil className="h-4 w-4" aria-hidden="true" />
          Rename
        </button>
        <button
          type="button"
          onClick={() => requestDelete(meetingId)}
          className={`${ACTION} hover:bg-red-50 hover:text-red-600 focus-visible:ring-red-500`}
        >
          <Trash2 className="h-4 w-4" aria-hidden="true" />
          Delete
        </button>
      </div>
      {dialogs}
    </header>
  );
}
