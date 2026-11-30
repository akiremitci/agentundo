/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Table.tsx
 * Author: Ahmet Kiremitci
 * Description: Dense, sticky-header table primitives for large data sets
 */

import type {
    HTMLAttributes,
    TableHTMLAttributes,
    TdHTMLAttributes,
    ThHTMLAttributes,
} from 'react';

import { cn } from '../../lib/cn';

/** Props of {@link Table}. */
export interface TableProps extends TableHTMLAttributes<HTMLTableElement> {
    /** Keeps the header row visible while the body scrolls. */
    sticky?: boolean;
    /** Reduces cell padding for long lists. */
    dense?: boolean;
    /** Optional caption; it is visually hidden and read by screen readers. */
    caption?: string;
}

/** Scroll container plus the styled table element. */
export function Table({ sticky, dense, caption, className, children, ...rest }: TableProps) {
    return (
        <div className={cn('au-table-wrap', sticky && 'au-table-wrap--sticky')}>
            <table
                className={cn(
                    'au-table',
                    sticky && 'au-table--sticky',
                    dense && 'au-table--dense',
                    className,
                )}
                {...rest}
            >
                {caption ? <caption className="au-table__caption">{caption}</caption> : null}
                {children}
            </table>
        </div>
    );
}

/** Table header section. */
export function THead({ className, ...rest }: HTMLAttributes<HTMLTableSectionElement>) {
    return <thead className={cn('au-table__head', className)} {...rest} />;
}

/** Table body section. */
export function TBody({ className, ...rest }: HTMLAttributes<HTMLTableSectionElement>) {
    return <tbody className={cn('au-table__body', className)} {...rest} />;
}

/** Props of {@link Tr}. */
export interface TrProps extends HTMLAttributes<HTMLTableRowElement> {
    /** Marks the row as selected, for example in a master-detail table. */
    selected?: boolean;
}

/** Table row. */
export function Tr({ selected = false, className, ...rest }: TrProps) {
    return (
        <tr
            className={cn(selected && 'au-table__row--selected', className)}
            aria-selected={selected || undefined}
            {...rest}
        />
    );
}

/** Props of {@link Th}. */
export interface ThProps extends ThHTMLAttributes<HTMLTableCellElement> {
    /** Right-aligns numeric columns so digits line up. */
    numeric?: boolean;
}

/** Header cell; defaults to a column scope. */
export function Th({ scope = 'col', numeric = false, className, ...rest }: ThProps) {
    return (
        <th
            scope={scope}
            className={cn('au-table__th', numeric && 'au-table__cell--numeric', className)}
            {...rest}
        />
    );
}

/** Props of {@link Td}. */
export interface TdProps extends TdHTMLAttributes<HTMLTableCellElement> {
    /** Right-aligns numeric columns so digits line up. */
    numeric?: boolean;
}

/** Data cell. */
export function Td({ numeric = false, className, ...rest }: TdProps) {
    return (
        <td
            className={cn('au-table__td', numeric && 'au-table__cell--numeric', className)}
            {...rest}
        />
    );
}
