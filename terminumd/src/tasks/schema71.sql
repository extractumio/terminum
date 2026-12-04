-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- terminum-supervisor.md AC-217: the Supervisor's chores find the tasks it wrote on from its own author, not by
-- walking every task of the project inside the store's write turn. Partial: only the Supervisor's own events pay
-- for it, and a query on another author never picks it.
CREATE INDEX events_author ON events (author, task) WHERE author GLOB 'supervisor:*';
