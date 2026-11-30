/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Field.tsx
 * Author: Ahmet Kiremitci
 * Description: Labelled form field plus consistently styled input controls
 */

import {
    cloneElement,
    isValidElement,
    useId,
    type InputHTMLAttributes,
    type ReactElement,
    type ReactNode,
    type SelectHTMLAttributes,
    type TextareaHTMLAttributes,
} from 'react';

import { cn } from '../../lib/cn';

/** Props of {@link Field}. */
export interface FieldProps {
    /** Visible label. */
    label: ReactNode;
    /** Guidance shown below the control. */
    hint?: ReactNode;
    /** Validation message; also marks the control invalid. */
    error?: ReactNode;
    /** Marks the control as required and appends an asterisk to the label. */
    required?: boolean;
    /** Id of the control; generated when omitted. */
    htmlFor?: string;
    className?: string;
    /** Exactly one form control. */
    children: ReactElement;
}

/**
 * Wires a label, hint and error message to one form control.
 *
 * The control receives a generated id plus `aria-describedby` and
 * `aria-invalid`, so screen readers announce the hint and the error without the
 * caller repeating any id.
 */
export function Field({
    label,
    hint,
    error,
    required = false,
    htmlFor,
    className,
    children,
}: FieldProps) {
    const generatedId = useId();
    const childId = isValidElement<{ id?: unknown }>(children) ? children.props.id : undefined;
    const controlId =
        htmlFor ?? (typeof childId === 'string' && childId.length > 0 ? childId : generatedId);
    const hintId = hint ? `${controlId}-hint` : undefined;
    const errorId = error ? `${controlId}-error` : undefined;
    const describedBy = [hintId, errorId].filter(Boolean).join(' ');

    const control = isValidElement(children)
        ? cloneElement(children as ReactElement<Record<string, unknown>>, {
              id: controlId,
              'aria-describedby': describedBy || undefined,
              'aria-invalid': error ? true : undefined,
              ...(required ? { required: true } : {}),
          })
        : children;

    return (
        <div className={cn('au-field', error ? 'au-field--invalid' : undefined, className)}>
            <label className="au-field__label" htmlFor={controlId}>
                {label}
                {required ? (
                    <span className="au-field__required" aria-hidden="true">
                        *
                    </span>
                ) : null}
            </label>
            {control}
            {hint ? (
                <p className="au-field__hint" id={hintId}>
                    {hint}
                </p>
            ) : null}
            {error ? (
                <p className="au-field__error" id={errorId}>
                    {error}
                </p>
            ) : null}
        </div>
    );
}

/** Props of {@link Input}. */
export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
    /** Applies the invalid border; `Field` sets this automatically. */
    invalid?: boolean;
}

/** Single-line text input. */
export function Input({ invalid = false, className, ...rest }: InputProps) {
    return (
        <input
            className={cn('au-input', invalid && 'au-input--invalid', className)}
            aria-invalid={invalid || undefined}
            {...rest}
        />
    );
}

/** Props of {@link Select}. */
export interface SelectProps extends SelectHTMLAttributes<HTMLSelectElement> {
    /** Applies the invalid border; `Field` sets this automatically. */
    invalid?: boolean;
}

/** Native select styled like the other controls. */
export function Select({ invalid = false, className, children, ...rest }: SelectProps) {
    return (
        <select
            className={cn('au-input', 'au-select', invalid && 'au-input--invalid', className)}
            aria-invalid={invalid || undefined}
            {...rest}
        >
            {children}
        </select>
    );
}

/** Props of {@link Textarea}. */
export interface TextareaProps extends TextareaHTMLAttributes<HTMLTextAreaElement> {
    /** Applies the invalid border; `Field` sets this automatically. */
    invalid?: boolean;
}

/** Multi-line text input. */
export function Textarea({ invalid = false, className, ...rest }: TextareaProps) {
    return (
        <textarea
            className={cn('au-input', 'au-textarea', invalid && 'au-input--invalid', className)}
            aria-invalid={invalid || undefined}
            {...rest}
        />
    );
}
