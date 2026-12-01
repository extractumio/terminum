-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- terminum-dispatcher.md AC-291: a pool agent may start on a host mapped to its project, in that host's folder; none: the project's place.
ALTER TABLE agents ADD COLUMN host TEXT;
