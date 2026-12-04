// FORK: UX review - turns the meeting list (titles like "031226 23:59 Name")
// into day groups with the date shown separately from the name.

export interface ForkListedMeeting {
  id: string;
  /** The title as stored. */
  title: string;
  /** The title without its date prefix. */
  name: string;
  /** "23:59", or null when the title has no date prefix. */
  time: string | null;
  day: Date | null;
}

export interface ForkMeetingGroup {
  label: string;
  meetings: ForkListedMeeting[];
}

const PREFIX = /^(\d{2})(\d{2})(\d{2}) (\d{2}):(\d{2})\s+(.*)$/;

export function forkListMeeting(meeting: { id: string; title: string }): ForkListedMeeting {
  const match = PREFIX.exec(meeting.title);
  if (!match) {
    return { id: meeting.id, title: meeting.title, name: meeting.title, time: null, day: null };
  }
  const [, dd, mm, yy, hh, min, name] = match;
  const day = new Date(2000 + Number(yy), Number(mm) - 1, Number(dd));
  const valid = day.getMonth() === Number(mm) - 1 && day.getDate() === Number(dd);
  return {
    id: meeting.id,
    title: meeting.title,
    name: name || meeting.title,
    time: valid ? `${hh}:${min}` : null,
    day: valid ? day : null,
  };
}

function dayLabel(day: Date, today: Date): string {
  const midnight = new Date(today.getFullYear(), today.getMonth(), today.getDate());
  const days = Math.round((midnight.getTime() - day.getTime()) / 86_400_000);
  if (days === 0) return 'Today';
  if (days === 1) return 'Yesterday';
  return day.toLocaleDateString(undefined, {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    ...(day.getFullYear() === today.getFullYear() ? {} : { year: 'numeric' }),
  });
}

/** Groups meetings by day, keeping the order they came in. */
export function forkGroupMeetings(
  meetings: { id: string; title: string }[],
  today: Date = new Date(),
): ForkMeetingGroup[] {
  const groups: ForkMeetingGroup[] = [];
  for (const meeting of meetings) {
    const listed = forkListMeeting(meeting);
    const label = listed.day ? dayLabel(listed.day, today) : 'Other';
    const last = groups[groups.length - 1];
    if (last && last.label === label) {
      last.meetings.push(listed);
    } else {
      groups.push({ label, meetings: [listed] });
    }
  }
  return groups;
}
