/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: tr.ts
 * Author: Ahmet Kiremitci
 * Description: Turkish dictionary entry point merging the per-section modules
 */

import type { Translations } from './en';
import { activity } from './tr/activity';
import { app } from './tr/app';
import { charts } from './tr/charts';
import { common } from './tr/common';
import { dashboard } from './tr/dashboard';
import { diff } from './tr/diff';
import { footer } from './tr/footer';
import { improvement } from './tr/improvement';
import { live } from './tr/live';
import { nav } from './tr/nav';
import { projects } from './tr/projects';
import { providers } from './tr/providers';
import { recovery } from './tr/recovery';
import { review } from './tr/review';
import { sections } from './tr/sections';
import { settings } from './tr/settings';
import { shell } from './tr/shell';
import { standards } from './tr/standards';
import { status } from './tr/status';

/**
 * Second locale that proves the i18n plumbing works end to end. The wording is
 * provisional and will be reviewed by a native speaker before the first release.
 * The annotation makes a missing or renamed English key a compile error.
 */
export const tr: Translations = {
    app,
    nav,
    sections,
    settings,
    standards,
    dashboard,
    projects,
    activity,
    recovery,
    live,
    common,
    review,
    improvement,
    providers,
    footer,
    shell,
    charts,
    diff,
    status,
};
