-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 012_hierarchical_tracking.sql
-- Author: Ahmet Kiremitci
-- Description: Line statistics and indexes for the hierarchical tracking view

-- Insertions and deletions are computed from the exact before/after bytes when
-- a change is observed. They stay NULL for a record written without content
-- analysis; the hierarchy reports such a total as incomplete instead of
-- estimating it from file sizes.
ALTER TABLE file_changes ADD COLUMN insertions INTEGER;
ALTER TABLE file_changes ADD COLUMN deletions INTEGER;

-- The hierarchy groups change sets by the effective attribution and filters by
-- provider, model, router and segment. These indexes keep the aggregate queries
-- from scanning every operation row.
CREATE INDEX operations_provider_idx ON operations (provider);
CREATE INDEX operations_model_idx ON operations (model);
CREATE INDEX operations_router_idx ON operations (router);
CREATE INDEX execution_segments_model_idx ON execution_segments (model);
CREATE INDEX execution_segments_provider_idx ON execution_segments (provider);
CREATE INDEX change_set_annotations_tool_id_idx ON change_set_annotations (tool_id);
CREATE INDEX change_set_annotations_execution_segment_id_idx
    ON change_set_annotations (execution_segment_id);
