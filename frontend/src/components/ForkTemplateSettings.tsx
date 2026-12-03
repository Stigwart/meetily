'use client';

// FORK: Settings -> Templates (F4). Which template each kind of meeting is
// summarised with, and the user's own templates.
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { ArrowDown, ArrowUp, Trash2 } from 'lucide-react';
import { toast } from 'sonner';
import type { ForkTemplateSettings as Settings } from '@/components/ForkAutoSummarySwitch';

interface Entry {
  id: string;
  name: string;
  description: string;
  custom: boolean;
}

interface Section {
  title: string;
  instruction: string;
  format: string;
  item_format?: string | null;
  example_item_format?: string | null;
}

interface Template {
  name: string;
  description: string;
  sections: Section[];
}

interface Editing {
  /** null while the template has never been saved. */
  id: string | null;
  template: Template;
}

interface Preview {
  status: 'running' | 'done' | 'error';
  text: string;
}

const SOURCES: { value: string; label: string }[] = [
  { value: 'google-meet', label: 'Google Meet' },
  { value: 'zoom', label: 'Zoom' },
  { value: 'slack-huddle', label: 'Slack huddle' },
  { value: 'manual', label: 'Recordings I start myself' },
  { value: 'import', label: 'Imported audio' },
];

const FORMATS: { value: string; label: string }[] = [
  { value: 'paragraph', label: 'Paragraph' },
  { value: 'list', label: 'List' },
  { value: 'string', label: 'Single line' },
];

const buttonClass =
  'px-3 py-2 text-sm border border-gray-300 rounded-md hover:bg-gray-50 transition-colors disabled:opacity-50';
const primaryButtonClass =
  'px-3 py-2 text-sm rounded-md bg-blue-600 text-white hover:bg-blue-700 transition-colors disabled:opacity-50';
const quietButtonClass =
  'px-2 py-1 text-sm text-gray-600 rounded-md hover:bg-gray-100 transition-colors disabled:opacity-50';
const inputClass = 'w-full rounded-md border border-gray-300 px-3 py-2 text-sm';

const emptySection = (): Section => ({ title: '', instruction: '', format: 'paragraph' });

/** The template as it is saved: trimmed, with empty optional fields removed. */
function cleaned(template: Template): Template {
  return {
    name: template.name.trim(),
    description: template.description.trim(),
    sections: template.sections.map(section => {
      const out: Section = {
        title: section.title.trim(),
        instruction: section.instruction.trim(),
        format: section.format,
      };
      if (section.format === 'list' && section.item_format?.trim()) {
        // Typed as one line; "\n" separates the header row from the divider row.
        out.item_format = section.item_format.trim().replace(/\\n/g, '\n');
      }
      if (section.example_item_format?.trim()) out.example_item_format = section.example_item_format;
      return out;
    }),
  };
}

function summaryMarkdown(data: unknown): string {
  let value = data;
  if (typeof value === 'string') {
    try {
      value = JSON.parse(value);
    } catch {
      return String(data);
    }
  }
  const markdown = (value as { markdown?: unknown } | null)?.markdown;
  return typeof markdown === 'string' ? markdown : '';
}

export function ForkTemplateSettings() {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [entries, setEntries] = useState<Entry[]>([]);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [meetings, setMeetings] = useState<{ id: string; title: string }[]>([]);
  const [previewMeeting, setPreviewMeeting] = useState('');
  const [preview, setPreview] = useState<Preview | null>(null);
  const previewRun = useRef(0);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const [loadedSettings, loadedEntries] = await Promise.all([
        invoke<Settings>('fork_templates_get_settings'),
        invoke<Entry[]>('fork_templates_list'),
      ]);
      setSettings(loadedSettings);
      setEntries(loadedEntries);
    } catch (error) {
      toast.error('Could not load templates', { description: String(error) });
    }
  }, []);

  useEffect(() => {
    refresh();
    invoke<{ id: string; title: string }[]>('api_get_meetings')
      .then(list => {
        setMeetings(list);
        if (list.length > 0) setPreviewMeeting(list[0].id);
      })
      .catch(() => setMeetings([]));
    return () => {
      // Leaving the page ends any preview.
      previewRun.current += 1;
      invoke('fork_templates_preview_finish').catch(() => {});
    };
  }, [refresh]);

  // Check the template as it is typed, with the app's own validator.
  useEffect(() => {
    if (!editing) {
      setProblem(null);
      return;
    }
    let cancelled = false;
    const timer = setTimeout(() => {
      invoke('api_validate_template', { templateJson: JSON.stringify(cleaned(editing.template)) })
        .then(() => !cancelled && setProblem(null))
        .catch(error => !cancelled && setProblem(String(error)));
    }, 300);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [editing]);

  const saveSettings = async (changes: Partial<Settings>) => {
    if (!settings) return;
    const previous = settings;
    const next = { ...settings, ...changes };
    setSettings(next);
    try {
      setSettings(await invoke<Settings>('fork_templates_set_settings', { settings: next }));
    } catch (error) {
      setSettings(previous);
      toast.error('Could not save the setting', { description: String(error) });
    }
  };

  const closePreview = () => {
    previewRun.current += 1;
    setPreview(null);
    invoke('fork_templates_preview_finish').catch(() => {});
  };

  const closeEditor = () => {
    closePreview();
    setEditing(null);
  };

  const startNew = () =>
    setEditing({ id: null, template: { name: '', description: '', sections: [emptySection()] } });

  const edit = async (id: string) => {
    try {
      const template = await invoke<Template>('fork_templates_get', { id });
      setEditing({
        id,
        template: {
          ...template,
          sections: template.sections.map(section => ({
            ...section,
            item_format: section.item_format?.replace(/\n/g, '\\n') ?? '',
          })),
        },
      });
    } catch (error) {
      toast.error('Could not open the template', { description: String(error) });
    }
  };

  const duplicate = async (entry: Entry) => {
    try {
      const id = await invoke<string>('fork_templates_duplicate', { id: entry.id, name: `${entry.name} (copy)` });
      await refresh();
      await edit(id);
    } catch (error) {
      toast.error('Could not duplicate the template', { description: String(error) });
    }
  };

  const remove = async (entry: Entry) => {
    // First click asks, second click deletes.
    if (confirmDelete !== entry.id) {
      setConfirmDelete(entry.id);
      return;
    }
    setConfirmDelete(null);
    try {
      await invoke('fork_templates_delete', { id: entry.id });
      if (editing?.id === entry.id) closeEditor();
      toast.success('Template deleted');
      await refresh();
    } catch (error) {
      toast.error('Could not delete the template', { description: String(error) });
    }
  };

  const importFile = async () => {
    try {
      const id = await invoke<string | null>('fork_templates_import');
      if (!id) return;
      toast.success('Template imported');
      await refresh();
    } catch (error) {
      toast.error('That file is not a valid template', { description: String(error) });
    }
  };

  const exportFile = async (entry: Entry) => {
    try {
      const path = await invoke<string | null>('fork_templates_export', { id: entry.id });
      if (path) toast.success('Template exported', { description: path });
    } catch (error) {
      toast.error('Could not export the template', { description: String(error) });
    }
  };

  const save = async () => {
    if (!editing) return;
    setBusy(true);
    try {
      await invoke<string>('fork_templates_save', {
        id: editing.id,
        template: cleaned(editing.template),
      });
      toast.success('Template saved');
      await refresh();
      closeEditor(); // back to the list, which now shows the saved template
    } catch (error) {
      toast.error('Could not save the template', { description: String(error) });
    } finally {
      setBusy(false);
    }
  };

  const runPreview = async () => {
    if (!editing || !previewMeeting) return;
    const run = ++previewRun.current;
    setPreview({ status: 'running', text: '' });
    try {
      const started = await invoke<{ preview_id: string }>('fork_templates_preview_start', {
        meetingId: previewMeeting,
        template: cleaned(editing.template),
      });
      // Summaries take from a few seconds to a few minutes, depending on the model.
      for (;;) {
        await new Promise(resolve => setTimeout(resolve, 2000));
        if (run !== previewRun.current) return;
        const result = await invoke<{ status: string; data: unknown; error: string | null }>('api_get_summary', {
          meetingId: started.preview_id,
        });
        if (run !== previewRun.current) return;
        const status = result.status.toLowerCase();
        if (status === 'completed') {
          setPreview({ status: 'done', text: summaryMarkdown(result.data) || 'The model returned an empty summary.' });
          break;
        }
        if (status === 'failed' || status === 'error' || status === 'cancelled') {
          setPreview({ status: 'error', text: result.error || 'The summary could not be generated.' });
          break;
        }
      }
    } catch (error) {
      if (run === previewRun.current) setPreview({ status: 'error', text: String(error) });
    } finally {
      if (run === previewRun.current) invoke('fork_templates_preview_finish').catch(() => {});
    }
  };

  if (!settings) {
    return (
      <div className="animate-pulse mt-6">
        <div className="h-4 bg-gray-200 rounded w-1/4 mb-4"></div>
        <div className="h-8 bg-gray-200 rounded mb-4"></div>
      </div>
    );
  }

  const updateTemplate = (changes: Partial<Template>) =>
    editing && setEditing({ ...editing, template: { ...editing.template, ...changes } });
  const updateSection = (index: number, changes: Partial<Section>) =>
    editing &&
    updateTemplate({
      sections: editing.template.sections.map((section, i) => (i === index ? { ...section, ...changes } : section)),
    });
  const moveSection = (index: number, by: number) => {
    if (!editing) return;
    const sections = [...editing.template.sections];
    const target = index + by;
    if (target < 0 || target >= sections.length) return;
    [sections[index], sections[target]] = [sections[target], sections[index]];
    updateTemplate({ sections });
  };

  const templateSelect = (value: string, onChange: (id: string) => void, allowDefault: boolean) => (
    <select
      className="rounded-md border border-gray-300 px-2 py-1.5 text-sm max-w-[16rem]"
      value={value}
      onChange={event => onChange(event.target.value)}
    >
      {allowDefault && <option value="">Use the default</option>}
      {entries.map(entry => (
        <option key={entry.id} value={entry.id}>
          {entry.name}
        </option>
      ))}
    </select>
  );

  const row = (entry: Entry) => (
    <div key={entry.id} className="flex items-center justify-between gap-4 py-2">
      <div className="min-w-0">
        <div className="text-sm font-medium">{entry.name}</div>
        <div className="text-xs text-gray-500">{entry.description}</div>
      </div>
      <div className="flex shrink-0 gap-1">
        {entry.custom && (
          <button className={quietButtonClass} onClick={() => edit(entry.id)}>
            Edit
          </button>
        )}
        <button className={quietButtonClass} onClick={() => duplicate(entry)}>
          Duplicate
        </button>
        <button className={quietButtonClass} onClick={() => exportFile(entry)}>
          Export
        </button>
        {entry.custom && (
          <button
            className={`${quietButtonClass} ${confirmDelete === entry.id ? 'text-red-600 font-medium' : ''}`}
            onClick={() => remove(entry)}
            onBlur={() => setConfirmDelete(null)}
          >
            {confirmDelete === entry.id ? 'Really delete?' : 'Delete'}
          </button>
        )}
      </div>
    </div>
  );

  const custom = entries.filter(entry => entry.custom);
  const builtIn = entries.filter(entry => !entry.custom);

  return (
    <div className="space-y-6 mt-6">
      <div>
        <h3 className="text-lg font-semibold mb-4">Templates</h3>
        <p className="text-sm text-gray-600">
          A template decides which sections a summary has. Every summary also starts with a “Meeting details” section
          (date, people, call link, agenda), whatever the template.
        </p>
      </div>

      <div className="p-4 border rounded-lg">
        <div className="font-medium mb-1">Which template to use</div>
        <div className="text-sm text-gray-600 mb-3">
          Used for the automatic summary when a meeting ends. You can still pick another template on the meeting itself
          and regenerate.
        </div>
        <div className="divide-y">
          <div className="flex items-center justify-between gap-4 py-2">
            <div className="text-sm font-medium">Default</div>
            {templateSelect(settings.default_template, id => saveSettings({ default_template: id }), false)}
          </div>
          {SOURCES.map(source => (
            <div key={source.value} className="flex items-center justify-between gap-4 py-2">
              <div className="text-sm">{source.label}</div>
              {templateSelect(
                settings.per_source[source.value] ?? '',
                id => {
                  const per_source = { ...settings.per_source };
                  if (id) per_source[source.value] = id;
                  else delete per_source[source.value];
                  saveSettings({ per_source });
                },
                true,
              )}
            </div>
          ))}
        </div>
      </div>

      <div className="p-4 border rounded-lg">
        <div className="flex items-center justify-between gap-4 mb-2">
          <div className="font-medium">Your templates</div>
          <div className="flex gap-2">
            <button className={buttonClass} onClick={importFile}>
              Import…
            </button>
            <button className={primaryButtonClass} onClick={startNew}>
              New template
            </button>
          </div>
        </div>
        {custom.length === 0 ? (
          <div className="text-sm text-gray-500 py-2">None yet. Create one, or duplicate a built-in template below.</div>
        ) : (
          <div className="divide-y">{custom.map(row)}</div>
        )}
      </div>

      {editing && (
        <div className="p-4 border-2 border-blue-200 rounded-lg space-y-4">
          <div className="font-medium">{editing.id ? 'Edit template' : 'New template'}</div>
          <div>
            <label className="text-sm font-medium">Name</label>
            <input
              className={inputClass}
              value={editing.template.name}
              placeholder="e.g. Board meeting"
              onChange={event => updateTemplate({ name: event.target.value })}
            />
          </div>
          <div>
            <label className="text-sm font-medium">Description</label>
            <input
              className={inputClass}
              value={editing.template.description}
              placeholder="When to use this template"
              onChange={event => updateTemplate({ description: event.target.value })}
            />
          </div>

          <div className="space-y-3">
            <div className="text-sm font-medium">Sections</div>
            {editing.template.sections.map((section, index) => (
              <div key={index} className="p-3 border rounded-md bg-gray-50 space-y-2">
                <div className="flex items-center gap-2">
                  <input
                    className={inputClass}
                    value={section.title}
                    placeholder="Section title, e.g. Action items"
                    onChange={event => updateSection(index, { title: event.target.value })}
                  />
                  <select
                    className="rounded-md border border-gray-300 px-2 py-2 text-sm"
                    value={section.format}
                    onChange={event => updateSection(index, { format: event.target.value })}
                  >
                    {FORMATS.map(format => (
                      <option key={format.value} value={format.value}>
                        {format.label}
                      </option>
                    ))}
                  </select>
                  <button
                    className={quietButtonClass}
                    title="Move up"
                    disabled={index === 0}
                    onClick={() => moveSection(index, -1)}
                  >
                    <ArrowUp className="w-4 h-4" />
                  </button>
                  <button
                    className={quietButtonClass}
                    title="Move down"
                    disabled={index === editing.template.sections.length - 1}
                    onClick={() => moveSection(index, 1)}
                  >
                    <ArrowDown className="w-4 h-4" />
                  </button>
                  <button
                    className={quietButtonClass}
                    title="Remove section"
                    disabled={editing.template.sections.length === 1}
                    onClick={() =>
                      updateTemplate({ sections: editing.template.sections.filter((_, i) => i !== index) })
                    }
                  >
                    <Trash2 className="w-4 h-4" />
                  </button>
                </div>
                <textarea
                  className={inputClass}
                  rows={2}
                  value={section.instruction}
                  placeholder="What should the summary put in this section?"
                  onChange={event => updateSection(index, { instruction: event.target.value })}
                />
                {section.format === 'list' && (
                  <input
                    className={`${inputClass} font-mono text-xs`}
                    value={section.item_format ?? ''}
                    placeholder="Optional table header, e.g. | **Owner** | Task | Due |\n| --- | --- | --- |"
                    spellCheck={false}
                    onChange={event => updateSection(index, { item_format: event.target.value })}
                  />
                )}
              </div>
            ))}
            <button
              className={buttonClass}
              onClick={() => updateTemplate({ sections: [...editing.template.sections, emptySection()] })}
            >
              Add section
            </button>
          </div>

          {problem && <div className="text-sm text-red-600">{problem}</div>}

          <div className="flex flex-wrap items-center gap-2">
            <button className={primaryButtonClass} disabled={busy || !!problem} onClick={save}>
              Save
            </button>
            <button className={buttonClass} onClick={closeEditor}>
              Close
            </button>
          </div>

          <div className="pt-3 border-t space-y-2">
            <div className="text-sm font-medium">Try it on a past meeting</div>
            <div className="text-xs text-gray-500">
              Runs this template (saved or not) on the meeting&apos;s transcript with your summary model. Nothing about
              the meeting is changed. The preview does not include the “Meeting details” section.
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <select
                className="rounded-md border border-gray-300 px-2 py-1.5 text-sm max-w-[22rem]"
                value={previewMeeting}
                onChange={event => setPreviewMeeting(event.target.value)}
              >
                {meetings.length === 0 && <option value="">No meetings yet</option>}
                {meetings.map(meeting => (
                  <option key={meeting.id} value={meeting.id}>
                    {meeting.title}
                  </option>
                ))}
              </select>
              <button
                className={buttonClass}
                disabled={!!problem || !previewMeeting || preview?.status === 'running'}
                onClick={runPreview}
              >
                {preview?.status === 'running' ? 'Summarising…' : 'Preview'}
              </button>
              {preview && (
                <button className={quietButtonClass} onClick={closePreview}>
                  {preview.status === 'running' ? 'Stop' : 'Clear'}
                </button>
              )}
            </div>
            {preview?.status === 'error' && <div className="text-sm text-red-600">{preview.text}</div>}
            {preview?.status === 'done' && (
              <pre className="max-h-96 overflow-auto whitespace-pre-wrap rounded-md border bg-white p-3 text-xs">
                {preview.text}
              </pre>
            )}
          </div>
        </div>
      )}

      <div className="p-4 border rounded-lg">
        <div className="font-medium mb-1">Built-in templates</div>
        <div className="text-sm text-gray-600 mb-2">These cannot be changed. Duplicate one to make your own version.</div>
        <div className="divide-y">{builtIn.map(row)}</div>
      </div>
    </div>
  );
}
