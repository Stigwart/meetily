'use client';

import React, { useState, useEffect } from 'react';
import { ArrowLeft, Settings2, Mic, Database as DatabaseIcon, SparkleIcon, FlaskConical, FolderOutput, Radio, CalendarDays, LayoutTemplate, BookA, Info } from 'lucide-react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { TranscriptSettings } from '@/components/TranscriptSettings';
import { RecordingSettings } from '@/components/RecordingSettings';
import { PreferenceSettings } from '@/components/PreferenceSettings';
import { SummaryModelSettings } from '@/components/SummaryModelSettings';
import { BetaSettings } from '@/components/BetaSettings';
import { About } from '@/components/About';
import { ForkExportSettings } from '@/components/ForkExportSettings'; // FORK
import { ForkAutoRecordSettings } from '@/components/ForkAutoRecordSettings'; // FORK
import { ForkCalendarSettings } from '@/components/ForkCalendarSettings'; // FORK
import { ForkTemplateSettings } from '@/components/ForkTemplateSettings'; // FORK
import { ForkVocabularySettings } from '@/components/ForkVocabularySettings'; // FORK
import { useConfig } from '@/contexts/ConfigContext';
import { Tabs, TabsList, TabsTrigger, TabsContent } from '@/components/ui/tabs';

// FORK: UX-4 - sections down the left, grouped, instead of ten tabs across the top.
const GROUPS = [
  {
    label: 'Recording',
    tabs: [
      { value: 'recording', label: 'Recordings', icon: Mic },
      { value: 'autorecord', label: 'Auto-record', icon: Radio },
    ],
  },
  {
    label: 'Meetings',
    tabs: [
      { value: 'calendar', label: 'Calendar', icon: CalendarDays },
      { value: 'templates', label: 'Templates', icon: LayoutTemplate },
      { value: 'vocabulary', label: 'Vocabulary', icon: BookA },
    ],
  },
  {
    label: 'AI models',
    tabs: [
      { value: 'Transcriptionmodels', label: 'Transcription', icon: DatabaseIcon },
      { value: 'summaryModels', label: 'Summary', icon: SparkleIcon },
    ],
  },
  {
    label: 'Storage',
    tabs: [{ value: 'export', label: 'Storage & Export', icon: FolderOutput }],
  },
  {
    label: 'App',
    tabs: [
      { value: 'general', label: 'General', icon: Settings2 },
      { value: 'beta', label: 'Beta', icon: FlaskConical },
      { value: 'about', label: 'About', icon: Info },
    ],
  },
] as const;

export default function SettingsPage() {
  const router = useRouter();
  const { transcriptModelConfig, setTranscriptModelConfig } = useConfig();

  const [activeTab, setActiveTab] = useState('recording');

  // Load saved transcript configuration on mount
  useEffect(() => {
    const loadTranscriptConfig = async () => {
      try {
        const config = await invoke('api_get_transcript_config') as any;
        if (config) {
          console.log('Loaded saved transcript config:', config);
          setTranscriptModelConfig({
            provider: config.provider || 'localWhisper',
            model: config.model || 'large-v3',
            apiKey: config.apiKey || null
          });
        }
      } catch (error) {
        console.error('Failed to load transcript config:', error);
      }
    };
    loadTranscriptConfig();
  }, [setTranscriptModelConfig]);

  return (
    <div className="h-screen bg-gray-50 flex flex-col">
      {/* Fixed Header */}
      <div className="sticky top-0 z-10 bg-gray-50 border-b border-gray-200">
        <div className="max-w-6xl mx-auto px-8 py-6">
          <div className="flex items-center gap-4">
            <button
              onClick={() => router.back()}
              className="flex items-center gap-2 text-gray-600 hover:text-gray-900 transition-colors"
            >
              <ArrowLeft className="w-5 h-5" />
              <span>Back</span>
            </button>
            <h1 className="text-3xl font-bold">Settings</h1>
          </div>
        </div>
      </div>

      {/* Scrollable Content */}
      <div className="flex-1 overflow-y-auto">
        <div className="max-w-6xl mx-auto p-8 pt-6">
          {/* Tabs */}
          <Tabs
            value={activeTab}
            onValueChange={setActiveTab}
            orientation="vertical"
            className="flex items-start gap-8"
          >
            <TabsList className="sticky top-0 flex h-auto w-48 flex-shrink-0 flex-col items-stretch justify-start gap-0.5 rounded-none bg-transparent p-0">
              {GROUPS.map(group => (
                <React.Fragment key={group.label}>
                  <div className="px-3 pb-1 pt-4 text-xs font-semibold uppercase tracking-wide text-gray-500 first:pt-0">
                    {group.label}
                  </div>
                  {group.tabs.map(tab => {
                    const Icon = tab.icon;
                    return (
                      <TabsTrigger
                        key={tab.value}
                        value={tab.value}
                        className="flex items-center justify-start gap-2 rounded-md px-3 py-2 text-sm text-gray-700 hover:bg-gray-100 data-[state=active]:bg-blue-50 data-[state=active]:text-blue-700 data-[state=active]:shadow-none"
                      >
                        <Icon className="h-4 w-4" />
                        {tab.label}
                      </TabsTrigger>
                    );
                  })}
                </React.Fragment>
              ))}
            </TabsList>

            <div className="min-w-0 flex-1 [&>[role=tabpanel]]:mt-0">
            <TabsContent value="general">
              <PreferenceSettings />
            </TabsContent>
            <TabsContent value="recording">
              <RecordingSettings />
            </TabsContent>
            {/* FORK: F2 auto-record settings */}
            <TabsContent value="autorecord">
              <ForkAutoRecordSettings />
            </TabsContent>
            {/* FORK: F3 calendar settings */}
            <TabsContent value="calendar">
              <ForkCalendarSettings />
            </TabsContent>
            {/* FORK: F4 templates */}
            <TabsContent value="templates">
              <ForkTemplateSettings />
            </TabsContent>
            {/* FORK: F5 vocabulary */}
            <TabsContent value="vocabulary">
              <ForkVocabularySettings />
            </TabsContent>
            {/* FORK: F1 export settings */}
            <TabsContent value="export">
              <ForkExportSettings />
            </TabsContent>
            <TabsContent value="Transcriptionmodels">
              <TranscriptSettings
                transcriptModelConfig={transcriptModelConfig}
                setTranscriptModelConfig={setTranscriptModelConfig}
              />
            </TabsContent>
            <TabsContent value="summaryModels">
              <SummaryModelSettings />
            </TabsContent>
            <TabsContent value="beta">
              <BetaSettings />
            </TabsContent>
            <TabsContent value="about">
              <div className="bg-white rounded-lg border border-gray-200 p-6 shadow-sm">
                <About />
              </div>
            </TabsContent>
            </div>
          </Tabs>
        </div>
      </div>
    </div>
  );
};
