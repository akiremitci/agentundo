/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Table.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the sticky, dense and accessible table primitives
 */

import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { Table, TBody, THead, Td, Th, Tr } from './Table';

/** One header row and one data row, the shape every list screen uses. */
function RunsTable() {
    return (
        <Table sticky dense caption="Recovery runs">
            <THead>
                <Tr>
                    <Th>Project</Th>
                    <Th numeric>Changes</Th>
                </Tr>
            </THead>
            <TBody>
                <Tr>
                    <Td>agentundo</Td>
                    <Td numeric>12</Td>
                </Tr>
            </TBody>
        </Table>
    );
}

describe('Table', () => {
    it('applies the sticky header and dense padding on request', () => {
        const { container } = render(<RunsTable />);

        const table = screen.getByRole('table', { name: 'Recovery runs' });
        expect(table).toHaveClass('au-table--sticky', 'au-table--dense');

        // The scroll container, not the table, carries the sticky behaviour.
        expect(container.querySelector('.au-table-wrap')).toHaveClass('au-table-wrap--sticky');
        expect(container.querySelector('caption')).toHaveClass('au-table__caption');
    });

    it('associates every column header with its column', () => {
        render(<RunsTable />);

        const project = screen.getByRole('columnheader', { name: 'Project' });
        const changes = screen.getByRole('columnheader', { name: 'Changes' });

        expect(project).toHaveAttribute('scope', 'col');
        expect(changes).toHaveAttribute('scope', 'col');
        expect(changes).toHaveClass('au-table__cell--numeric');

        const row = screen.getByRole('row', { name: 'agentundo 12' });
        expect(within(row).getByRole('cell', { name: 'agentundo' })).toBeInTheDocument();
        expect(within(row).getByRole('cell', { name: '12' })).toHaveClass(
            'au-table__cell--numeric',
        );
    });

    it('marks a selected row for assistive technology', () => {
        render(
            <Table caption="Sessions">
                <TBody>
                    <Tr selected>
                        <Td>session-1</Td>
                    </Tr>
                </TBody>
            </Table>,
        );

        const row = screen.getByRole('row', { name: 'session-1' });
        expect(row).toHaveAttribute('aria-selected', 'true');
        expect(row).toHaveClass('au-table__row--selected');
    });

    it('renders no fake rows for an empty body', () => {
        render(
            <Table caption="Empty runs">
                <THead>
                    <Tr>
                        <Th>Project</Th>
                    </Tr>
                </THead>
                <TBody />
            </Table>,
        );

        // Only the header row exists; an empty state belongs to the screen.
        expect(screen.getAllByRole('row')).toHaveLength(1);
        expect(screen.queryAllByRole('cell')).toHaveLength(0);
    });
});
