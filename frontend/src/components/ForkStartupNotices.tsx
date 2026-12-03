'use client';

// FORK: shows one-off notices from fork-only startup work (data import).
import { useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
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
            description: `${outcome.error}. Meetnote started with no meetings; your Meetily data is unchanged.`,
            duration: 30000,
          });
        }
      })
      .catch(error => console.error('Failed to read import outcome:', error));
    return () => {
      cancelled = true;
    };
  }, []);

  return null;
}
