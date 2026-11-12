/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: main.tsx
 * Author: Ahmet Kiremitci
 * Description: Browser entry point that mounts the React application
 */

import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { App } from './App';
import './styles/tokens.css';
import './styles/global.css';

const container = document.getElementById('root');
if (!container) {
    throw new Error('The #root container is missing from index.html');
}

createRoot(container).render(
    <StrictMode>
        <App />
    </StrictMode>,
);
