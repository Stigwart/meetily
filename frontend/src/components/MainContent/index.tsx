'use client';

import React from 'react';

interface MainContentProps {
  children: React.ReactNode;
}

// FORK: UX-5 - the sidebar is a fixed-width rail, so the margin is constant.
const MainContent: React.FC<MainContentProps> = ({ children }) => (
  <main className="ml-16 min-w-0 flex-1 overflow-hidden">
    <div className="pl-8 min-w-0 w-full max-w-full overflow-hidden">
      {children}
    </div>
  </main>
);

export default MainContent;
