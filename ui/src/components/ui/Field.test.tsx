/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Field.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for label, hint, error and required wiring of a form field
 */

import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { Field, Input } from './Field';

describe('Field', () => {
    it('announces the error and describes the control with the hint and the error', () => {
        render(
            <Field
                label="Project path"
                hint="Use an absolute path."
                error="The path does not exist."
            >
                <Input />
            </Field>,
        );

        const input = screen.getByRole('textbox', { name: 'Project path' });

        expect(input).toHaveAttribute('aria-invalid', 'true');
        expect(input).toHaveAccessibleDescription(
            /Use an absolute path\..*The path does not exist\./,
        );

        const describedBy = input.getAttribute('aria-describedby');
        expect(describedBy).toBeTruthy();
        const ids = (describedBy ?? '').split(' ');
        expect(ids).toHaveLength(2);
        for (const id of ids) {
            expect(document.getElementById(id)).not.toBeNull();
        }
    });

    it('leaves a valid field without aria-invalid and describes only the hint', () => {
        render(
            <Field label="Project name" hint="Shown in the project list.">
                <Input />
            </Field>,
        );

        const input = screen.getByRole('textbox', { name: 'Project name' });

        expect(input).not.toHaveAttribute('aria-invalid');
        expect(input).toHaveAccessibleDescription('Shown in the project list.');
        expect(input.getAttribute('aria-describedby')?.split(' ')).toHaveLength(1);
    });

    it('marks a required field for both assistive technology and the native form', () => {
        render(
            <Field label="Repository" required>
                <Input />
            </Field>,
        );

        const input = screen.getByRole('textbox', { name: /Repository/ });
        expect(input).toBeRequired();
        expect(input).toHaveAccessibleName('Repository');
    });

    it('keeps an id supplied by the caller so an external label still matches', () => {
        render(
            <Field label="Branch" htmlFor="branch-name">
                <Input id="branch-name" />
            </Field>,
        );

        const input = screen.getByLabelText('Branch');
        expect(input).toHaveAttribute('id', 'branch-name');
    });
});
