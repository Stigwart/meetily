import { expect, test } from 'bun:test';
import { forkGroupMeetings, forkListMeeting } from '../../src/lib/forkMeetingList';

test('the date prefix is split from the name', () => {
  const meeting = forkListMeeting({ id: 'a', title: '031226 23:59 Budget review' });
  expect(meeting.name).toBe('Budget review');
  expect(meeting.time).toBe('23:59');
  expect(meeting.day?.getFullYear()).toBe(2026);
  expect(meeting.day?.getMonth()).toBe(11);
  expect(meeting.day?.getDate()).toBe(3);
});

test('titles without a valid date prefix are left alone', () => {
  expect(forkListMeeting({ id: 'a', title: 'Imported call' }).time).toBeNull();
  expect(forkListMeeting({ id: 'a', title: '321326 10:00 Odd' }).day).toBeNull();
});

test('meetings are grouped by day in the order given', () => {
  const groups = forkGroupMeetings(
    [
      { id: '1', title: '041226 09:00 Stand-up' },
      { id: '2', title: '031226 23:59 Late call' },
      { id: '3', title: '031226 10:00 Planning' },
      { id: '4', title: 'Imported call' },
    ],
    new Date(2026, 11, 4, 12, 0),
  );
  expect(groups.map(group => group.label)).toEqual(['Today', 'Yesterday', 'Other']);
  expect(groups[1].meetings.map(meeting => meeting.id)).toEqual(['2', '3']);
});
