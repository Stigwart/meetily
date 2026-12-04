'use client';

// FORK: UX review - the name and date of the meeting being viewed. Read-only:
// renaming stays where it was (the pencil in the sidebar).
import React from 'react';
import { forkListMeeting } from '@/lib/forkMeetingList';

export function ForkMeetingHeading({ title }: { title: string }) {
  if (!title) return null;
  const meeting = forkListMeeting({ id: '', title });
  const date = meeting.day?.toLocaleDateString(undefined, {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    year: 'numeric',
  });
  return (
    <header className="flex flex-shrink-0 items-baseline gap-3 border-b border-gray-200 bg-white px-6 py-3">
      <h1 className="min-w-0 truncate text-lg font-semibold text-gray-900" title={meeting.name}>
        {meeting.name}
      </h1>
      {date && (
        <span className="flex-shrink-0 text-sm text-gray-600">
          {date} · {meeting.time}
        </span>
      )}
    </header>
  );
}
