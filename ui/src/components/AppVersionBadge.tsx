/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AppVersionBadge.tsx
 * Author: Ahmet Kiremitci
 * Description: Application version read from the desktop shell, hidden without it
 */

import { useEffect, useState } from 'react';

import { useI18n } from '../i18n';
import { BROWSER_PREVIEW_VERSION, ipc } from '../ipc/client';

/**
 * Shows the version reported by the `app_version` command.
 *
 * The browser preview answers with a clearly marked placeholder version, and a
 * missing bridge rejects the call. Both cases render nothing: the badge never
 * invents a version and never blocks the header while it is being read.
 */
export function AppVersionBadge() {
    const { t } = useI18n();
    const [version, setVersion] = useState<string | null>(null);

    useEffect(() => {
        let cancelled = false;

        void ipc
            .appVersion()
            .then((info) => {
                if (cancelled) {
                    return;
                }
                // The browser preview reports a sentinel value that is not a
                // real release; showing it would look like a product version.
                if (info.version && info.version !== BROWSER_PREVIEW_VERSION.version) {
                    setVersion(info.version);
                }
            })
            .catch(() => {
                // A missing desktop bridge simply leaves the badge empty.
            });

        return () => {
            cancelled = true;
        };
    }, []);

    if (!version) {
        return null;
    }

    const label = `${t('shell.versionLabel')} ${version}`;

    return (
        <span className="app-version" title={label} aria-label={label}>
            v{version}
        </span>
    );
}
