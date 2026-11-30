/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: en.ts
 * Author: Ahmet Kiremitci
 * Description: English dictionary entry point merging the per-section modules
 */

import { activity } from './en/activity';
import { app } from './en/app';
import { charts } from './en/charts';
import { common } from './en/common';
import { dashboard } from './en/dashboard';
import { diff } from './en/diff';
import { footer } from './en/footer';
import { improvement } from './en/improvement';
import { live } from './en/live';
import { nav } from './en/nav';
import { projects } from './en/projects';
import { providers } from './en/providers';
import { recovery } from './en/recovery';
import { review } from './en/review';
import { sections } from './en/sections';
import { settings } from './en/settings';
import { shell } from './en/shell';
import { standards } from './en/standards';
import { status } from './en/status';

/**
 * English is the canonical dictionary: every locale must provide the same keys,
 * because `Translations` is derived from this object.
 */
export const en = {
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

/** Canonical translation shape shared by every locale. */
export type Translations = typeof en;
