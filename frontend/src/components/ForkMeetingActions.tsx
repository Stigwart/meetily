'use client';

// FORK: UX-5 - renaming and deleting a meeting, shared by the Meetings page
// and the meeting page. (These lived on the sidebar's meeting list, which the
// icon rail replaced.)
import React, { useCallback, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import Analytics from '@/lib/analytics';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import type { CurrentMeeting } from '@/components/Sidebar/SidebarProvider';
import { ConfirmationModal } from '@/components/ConfirmationModel/confirmation-modal';
import { Dialog, DialogContent, DialogFooter, DialogTitle } from '@/components/ui/dialog';
import { VisuallyHidden } from '@/components/ui/visually-hidden';

interface Options {
  /** Called after a meeting's title has been saved. */
  onRenamed?: (meetingId: string, title: string) => void;
}

export function useForkMeetingActions({ onRenamed }: Options = {}) {
  const router = useRouter();
  const { meetings, setMeetings, currentMeeting, setCurrentMeeting } = useSidebar();
  const [renaming, setRenaming] = useState<CurrentMeeting | null>(null);
  const [draftTitle, setDraftTitle] = useState('');
  const [deletingId, setDeletingId] = useState<string | null>(null);

  const requestRename = useCallback((meeting: CurrentMeeting) => {
    setRenaming(meeting);
    setDraftTitle(meeting.title);
  }, []);

  const requestDelete = useCallback((meetingId: string) => setDeletingId(meetingId), []);

  const closeRename = () => {
    setRenaming(null);
    setDraftTitle('');
  };

  const confirmRename = async () => {
    if (!renaming) return;
    const title = draftTitle.trim();
    if (!title) {
      toast.error('Meeting title cannot be empty');
      return;
    }
    try {
      await invoke('api_save_meeting_title', { meetingId: renaming.id, title });
      setMeetings(meetings.map(m => (m.id === renaming.id ? { ...m, title } : m)));
      if (currentMeeting?.id === renaming.id) {
        setCurrentMeeting({ id: renaming.id, title });
      }
      onRenamed?.(renaming.id, title);
      Analytics.trackButtonClick('edit_meeting_title', 'meetings');
      toast.success('Meeting title updated successfully');
      closeRename();
    } catch (error) {
      console.error('Failed to update meeting title:', error);
      toast.error('Failed to update meeting title', {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const confirmDelete = async () => {
    const meetingId = deletingId;
    setDeletingId(null);
    if (!meetingId) return;
    try {
      await invoke('api_delete_meeting', { meetingId });
      setMeetings(meetings.filter(m => m.id !== meetingId));
      Analytics.trackMeetingDeleted(meetingId);
      toast.success('Meeting deleted successfully', {
        description: 'All associated data has been removed',
      });
      if (currentMeeting?.id === meetingId) {
        setCurrentMeeting({ id: 'intro-call', title: '+ New Call' });
        router.push('/');
      }
    } catch (error) {
      console.error('Failed to delete meeting:', error);
      toast.error('Failed to delete meeting', {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const dialogs = (
    <>
      <ConfirmationModal
        isOpen={deletingId !== null}
        text="Are you sure you want to delete this meeting? This action cannot be undone."
        onConfirm={confirmDelete}
        onCancel={() => setDeletingId(null)}
      />
      <Dialog open={renaming !== null} onOpenChange={open => { if (!open) closeRename(); }}>
        <DialogContent className="sm:max-w-[425px]">
          <VisuallyHidden>
            <DialogTitle>Rename meeting</DialogTitle>
          </VisuallyHidden>
          <div className="py-4">
            <h3 className="mb-4 text-lg font-semibold">Rename meeting</h3>
            <label htmlFor="fork-meeting-title" className="mb-2 block text-sm font-medium text-gray-700">
              Meeting title
            </label>
            <input
              id="fork-meeting-title"
              type="text"
              value={draftTitle}
              onChange={e => setDraftTitle(e.target.value)}
              onKeyDown={e => { if (e.key === 'Enter') confirmRename(); }}
              className="w-full rounded-md border border-gray-300 px-3 py-2 focus:border-transparent focus:outline-none focus:ring-2 focus:ring-blue-500"
              placeholder="Enter meeting title"
              autoFocus
            />
          </div>
          <DialogFooter>
            <button
              type="button"
              onClick={closeRename}
              className="rounded-md bg-gray-100 px-4 py-2 text-sm font-medium text-gray-700 transition-colors hover:bg-gray-200"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={confirmRename}
              className="rounded-md bg-blue-600 px-4 py-2 text-sm font-medium text-white transition-colors hover:bg-blue-700"
            >
              Save
            </button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );

  return { requestRename, requestDelete, dialogs };
}
