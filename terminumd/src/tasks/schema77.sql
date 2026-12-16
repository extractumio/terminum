-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- AC-306. The server's CLI handles authentication.
CREATE TABLE project_ci (
  project TEXT PRIMARY KEY REFERENCES projects ON DELETE CASCADE,
  provider TEXT NOT NULL CHECK(provider IN ('github', 'gitlab')),
  path TEXT NOT NULL
);
