'use client';

// FORK: shows one-off notices from fork-only startup work (data import).
import { useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';

type ImportOutcome =
  | { status: 'imported'; database: boolean; settings_files: string[]; model_files: number; templates: number; warnings: string[] }
  | { status: 'failed'; error: string };

export default function ForkStartupNotices() {
  useEffect(() => {
    let cancelled = false;
    invoke<ImportOutcome | null>('fork_import_outcome')
      .then(outcome => {
        if (cancelled || !outcome) return;
        if (outcome.status === 'imported') {
          if (outcome.warnings.length > 0) {
            toast.warning('Your Meetily data was imported, with some items skipped', {
              description: `${outcome.warnings.length} item(s) could not be copied. Details are in the app log.`,
              duration: 15000,
            });
          } else {
            toast.success('Your Meetily data was imported', {
              description: 'Meetings, settings and AI models were copied. The official app\'s data was left untouched.',
              duration: 10000,
            });
          }
        } else if (outcome.status === 'failed') {
          toast.error('Could not import your Meetily data', {
            description: `${outcome.error}. Notewright started with no meetings; your earlier data is unchanged.`,
            duration: 30000,
          });
        }
      })
      .catch(error => console.error('Failed to read import outcome:', error));
    return () => {
      cancelled = true;
    };
  }, []);

  // FORK (N5): the audio converter is missing -> say so and offer to download it again.
  useEffect(() => {
    const offerFfmpegDownload = (title: string, message: string) => {
      toast.error(title, {
        id: 'fork-ffmpeg-missing',
        description: message,
        duration: Infinity,
        action: {
          label: 'Download again',
          onClick: () => {
            toast.promise(invoke('fork_ffmpeg_redownload'), {
              loading: 'Downloading the audio converter…',
              success: 'Audio converter restored. New recordings will include audio.',
              error: error => `Could not restore the audio converter. ${error}`,
            });
          },
        },
      });
    };

    invoke<boolean>('fork_ffmpeg_available')
      .then(available => {
        if (!available) {
          offerFfmpegDownload(
            'Audio converter missing',
            'The audio converter (FFmpeg) that ships with Notewright is missing. Until it is restored, recordings are saved without audio (transcripts still work).',
          );
        }
      })
      .catch(error => console.error('Failed to check FFmpeg:', error));

    // Problems upstream only wrote to the log (e.g. audio not saved).
    const unlisten = listen<{ title: string; message: string; action: string | null }>('fork-notice', event => {
      const { title, message, action } = event.payload;
      if (action === 'redownload_ffmpeg') {
        offerFfmpegDownload(title, message);
      } else {
        toast.error(title, { description: message, duration: 30000 });
      }
    });
    return () => {
      unlisten.then(fn => fn());
    };
  }, []);

  // FORK: F1 - tell the user what happened to each export.
  useEffect(() => {
    type ExportEvent = { meeting_id: string; status: 'exported' | 'queued' | 'failed'; message: string | null; path: string | null };
    const unlisten = listen<ExportEvent>('fork-export', event => {
      const { status, message, path } = event.payload;
      if (status === 'exported') {
        toast.success('Meeting exported', { description: path ?? undefined, id: `fork-export-${event.payload.meeting_id}` });
      } else if (status === 'queued') {
        toast.warning('Export folder unavailable', {
          description: `${message ?? ''} The meeting is safe and will be exported when the folder is back.`,
          id: 'fork-export-queued',
          duration: 15000,
        });
      } else {
        toast.error('Meeting export failed', { description: message ?? undefined, duration: 15000 });
      }
    });
    return () => {
      unlisten.then(fn => fn());
    };
  }, []);

  return null;
}
