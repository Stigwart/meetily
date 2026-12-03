'use client';

// FORK: F5 - Settings -> Vocabulary. Names and terms the app should spell
// correctly, plus "heard -> correct" pairs fixed in every transcript.
import React, { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { ArrowRight, Plus, X } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';

interface Correction {
  heard: string;
  correct: string;
}

interface Vocabulary {
  terms: string[];
  corrections: Correction[];
}

interface VocabularyView {
  vocabulary: Vocabulary;
  engine: string;
  engine_uses_terms: boolean;
}

interface ApplyReport {
  meetings_changed: number;
  corrections: number;
  backup: string;
}

export function ForkVocabularySettings() {
  const [view, setView] = useState<VocabularyView | null>(null);
  const [term, setTerm] = useState('');
  const [heard, setHeard] = useState('');
  const [correct, setCorrect] = useState('');
  const [applying, setApplying] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [report, setReport] = useState<ApplyReport | null>(null);

  useEffect(() => {
    invoke<VocabularyView>('fork_vocabulary_get')
      .then(setView)
      .catch(error => toast.error('Could not load the vocabulary', { description: String(error) }));
  }, []);

  const save = async (vocabulary: Vocabulary) => {
    if (!view) return;
    const previous = view;
    setView({ ...view, vocabulary });
    try {
      const saved = await invoke<Vocabulary>('fork_vocabulary_set', { vocabulary });
      setView({ ...view, vocabulary: saved });
    } catch (error) {
      setView(previous);
      toast.error('Could not save the vocabulary', { description: String(error) });
    }
  };

  const addTerm = () => {
    const value = term.trim();
    if (!view || !value) return;
    setTerm('');
    save({ ...view.vocabulary, terms: [...view.vocabulary.terms, value] });
  };

  const addCorrection = () => {
    const pair = { heard: heard.trim(), correct: correct.trim() };
    if (!view || !pair.heard || !pair.correct) return;
    setHeard('');
    setCorrect('');
    save({ ...view.vocabulary, corrections: [...view.vocabulary.corrections, pair] });
  };

  const applyToPast = async () => {
    if (!confirming) {
      setConfirming(true);
      return;
    }
    setConfirming(false);
    setApplying(true);
    setReport(null);
    try {
      setReport(await invoke<ApplyReport>('fork_vocabulary_apply_to_past'));
    } catch (error) {
      toast.error('Could not update past meetings', { description: String(error) });
    } finally {
      setApplying(false);
    }
  };

  if (!view) {
    return <p className="text-sm text-gray-600">Loading…</p>;
  }
  const { terms, corrections } = view.vocabulary;

  return (
    <div className="space-y-6">
      <div className="bg-white rounded-lg border border-gray-200 p-6 shadow-sm">
        <h3 className="text-lg font-semibold text-gray-900 mb-2">Names and terms</h3>
        <p className="text-sm text-gray-600 mb-4">
          Company names, people and jargon the app should spell correctly. Summaries always use these
          spellings. For meetings matched to a calendar event, the attendees&apos; names and companies
          are added automatically.
        </p>
        {!view.engine_uses_terms && (
          <p className="text-sm text-amber-800 bg-amber-50 border border-amber-200 rounded-md p-3 mb-4">
            Your transcription engine (Parakeet) cannot be given a word list, so these terms only guide
            summaries. To fix how words appear in transcripts, add corrections below. Whisper does use
            this list while transcribing.
          </p>
        )}
        <div className="flex flex-wrap gap-2 mb-4">
          {terms.length === 0 && <span className="text-sm text-gray-500">No terms yet.</span>}
          {terms.map(item => (
            <span
              key={item}
              className="inline-flex items-center gap-1 rounded-full bg-gray-100 px-3 py-1 text-sm text-gray-800"
            >
              {item}
              <button
                type="button"
                aria-label={`Remove ${item}`}
                className="text-gray-500 hover:text-gray-900"
                onClick={() => save({ ...view.vocabulary, terms: terms.filter(t => t !== item) })}
              >
                <X className="h-3 w-3" />
              </button>
            </span>
          ))}
        </div>
        <div className="flex gap-2 max-w-md">
          <Input
            value={term}
            placeholder="Add a name or term"
            onChange={event => setTerm(event.target.value)}
            onKeyDown={event => event.key === 'Enter' && addTerm()}
          />
          <Button variant="outline" onClick={addTerm} disabled={!term.trim()}>
            <Plus className="h-4 w-4 mr-1" />
            Add
          </Button>
        </div>
      </div>

      <div className="bg-white rounded-lg border border-gray-200 p-6 shadow-sm">
        <h3 className="text-lg font-semibold text-gray-900 mb-2">Corrections</h3>
        <p className="text-sm text-gray-600 mb-4">
          When a transcript contains the words on the left, they are replaced with the words on the
          right. Whole words only, and capital letters don&apos;t matter. Applied to every new recording.
        </p>
        <div className="space-y-2 mb-4">
          {corrections.length === 0 && <span className="text-sm text-gray-500">No corrections yet.</span>}
          {corrections.map(pair => (
            <div key={pair.heard} className="flex items-center gap-2 text-sm text-gray-800">
              <span className="rounded bg-gray-100 px-2 py-1">{pair.heard}</span>
              <ArrowRight className="h-4 w-4 text-gray-400" />
              <span className="rounded bg-gray-100 px-2 py-1">{pair.correct}</span>
              <button
                type="button"
                aria-label={`Remove correction for ${pair.heard}`}
                className="text-gray-500 hover:text-gray-900"
                onClick={() =>
                  save({ ...view.vocabulary, corrections: corrections.filter(c => c.heard !== pair.heard) })
                }
              >
                <X className="h-4 w-4" />
              </button>
            </div>
          ))}
        </div>
        <div className="flex items-center gap-2 max-w-xl">
          <Input value={heard} placeholder="What you see (e.g. hassle badger)" onChange={e => setHeard(e.target.value)} />
          <ArrowRight className="h-4 w-4 text-gray-400 shrink-0" />
          <Input
            value={correct}
            placeholder="What it should say (e.g. Hustle Badger)"
            onChange={e => setCorrect(e.target.value)}
            onKeyDown={event => event.key === 'Enter' && addCorrection()}
          />
          <Button variant="outline" onClick={addCorrection} disabled={!heard.trim() || !correct.trim()}>
            <Plus className="h-4 w-4 mr-1" />
            Add
          </Button>
        </div>
      </div>

      <div className="bg-white rounded-lg border border-gray-200 p-6 shadow-sm">
        <h3 className="text-lg font-semibold text-gray-900 mb-2">Past meetings</h3>
        <p className="text-sm text-gray-600 mb-4">
          Apply your corrections to the transcripts of meetings you have already recorded, and update
          their files. A backup of the database is made first. Summaries are not rewritten; regenerate a
          summary if you want it to pick up the changes.
        </p>
        <div className="flex items-center gap-3">
          <Button variant="outline" onClick={applyToPast} disabled={applying || corrections.length === 0}>
            {applying ? 'Updating…' : confirming ? 'Click again to confirm' : 'Apply to past meetings'}
          </Button>
          {confirming && (
            <button type="button" className="text-sm text-gray-600 underline" onClick={() => setConfirming(false)}>
              Cancel
            </button>
          )}
        </div>
        {report && (
          <p className="text-sm text-gray-700 mt-4">
            {report.corrections === 0
              ? 'Nothing needed changing.'
              : `Made ${report.corrections} correction${report.corrections === 1 ? '' : 's'} in ${report.meetings_changed} meeting${report.meetings_changed === 1 ? '' : 's'}.`}{' '}
            Backup saved to <span className="font-mono text-xs break-all">{report.backup}</span>
          </p>
        )}
      </div>
    </div>
  );
}
