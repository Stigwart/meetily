'use client';

// FORK: UX-5 - the sidebar is a fixed icon rail. The meeting list lives on
// the Meetings page, so there is no expanded view and no show/hide control.
import React from 'react';
import { Mic, NotebookPen, Search, Settings, Square, Upload } from 'lucide-react';
import { useRouter, usePathname } from 'next/navigation';
import { useSidebar } from './SidebarProvider';
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from '@/components/ui/tooltip';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useImportDialog } from '@/contexts/ImportDialogContext';
import { useConfig } from '@/contexts/ConfigContext';
import { FORK_OPEN_SEARCH } from '@/components/ForkSearchPanel';

interface RailButtonProps {
  label: string;
  onClick: () => void;
  active?: boolean;
  children: React.ReactNode;
}

function RailButton({ label, onClick, active = false, children }: RailButtonProps) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          onClick={onClick}
          aria-label={label}
          aria-current={active ? 'page' : undefined}
          className={`rounded-lg p-2 text-gray-600 transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 ${active ? 'bg-gray-100' : 'hover:bg-gray-100'}`}
        >
          {children}
        </button>
      </TooltipTrigger>
      <TooltipContent side="right">
        <p>{label}</p>
      </TooltipContent>
    </Tooltip>
  );
}

const Sidebar: React.FC = () => {
  const router = useRouter();
  const pathname = usePathname();
  const { handleRecordingToggle } = useSidebar();
  // Recording state comes from RecordingStateContext (single source of truth)
  const { isRecording } = useRecordingState();
  const { openImportDialog } = useImportDialog();
  const { betaFeatures } = useConfig();

  const onMeetings = pathname === '/' || !!pathname?.includes('/meeting-details');
  const recordLabel = isRecording ? 'Recording in progress...' : 'Start recording';

  return (
    <nav
      aria-label="Main"
      className="fixed left-0 top-0 z-40 flex h-screen w-16 flex-col items-center border-r bg-white shadow-sm"
    >
      <TooltipProvider>
        <div className="mt-4 flex flex-col items-center space-y-4">
          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                onClick={handleRecordingToggle}
                disabled={isRecording}
                aria-label={recordLabel}
                className={`rounded-full bg-red-500 p-2 shadow-sm transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-red-500 focus-visible:ring-offset-2 ${isRecording ? 'cursor-not-allowed' : 'hover:bg-red-600'}`}
              >
                {isRecording ? (
                  <Square className="h-5 w-5 text-white" aria-hidden="true" />
                ) : (
                  <Mic className="h-5 w-5 text-white" aria-hidden="true" />
                )}
              </button>
            </TooltipTrigger>
            <TooltipContent side="right">
              <p>{recordLabel}</p>
            </TooltipContent>
          </Tooltip>

          <RailButton label="Meetings" onClick={() => router.push('/')} active={onMeetings}>
            <NotebookPen className="h-5 w-5" aria-hidden="true" />
          </RailButton>

          <RailButton
            label="Search (⌘K)"
            onClick={() => window.dispatchEvent(new Event(FORK_OPEN_SEARCH))}
          >
            <Search className="h-5 w-5" aria-hidden="true" />
          </RailButton>

          {betaFeatures.importAndRetranscribe && (
            <RailButton label="Upload audio" onClick={() => openImportDialog()}>
              <Upload className="h-5 w-5" aria-hidden="true" />
            </RailButton>
          )}

          <RailButton
            label="Settings"
            onClick={() => router.push('/settings')}
            active={pathname === '/settings'}
          >
            <Settings className="h-5 w-5" aria-hidden="true" />
          </RailButton>
        </div>
      </TooltipProvider>
    </nav>
  );
};

export default Sidebar;
