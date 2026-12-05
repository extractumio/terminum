-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- terminum-kanban.md AC-296: a move to FAILED keeps its cause (`$.cause`, tasks/failure.rs). A move made before
-- causes were kept gets it from the reason its mover wrote with it, by the fixed words of that time; other words:
-- 'unknown', and its window says the cause was not recorded.

UPDATE events AS m SET data = json_set(coalesce(m.data, '{}'), '$.cause', (
  SELECT CASE
    WHEN json_extract(m.data, '$.archived') THEN 'not_wanted'
    WHEN w.text = 'The human gave up on it.' THEN 'gave_up'
    WHEN w.text LIKE 'No answer in 24 hours.%' THEN 'unanswered'
    WHEN w.text LIKE 'The agent''s turn failed:%' THEN 'turn_failed'
    WHEN w.text LIKE 'Time budget of %' THEN 'budget'
    WHEN w.text LIKE 'Memory limit of %' THEN 'memory'
    WHEN w.text LIKE 'Session did not start:%' OR w.text LIKE 'It did not start:%'
      OR w.text IN ('Its schedule was paused.', 'Its schedule was deleted.') OR w.text LIKE 'Superseded by %'
      OR w.text LIKE '% called off its wait for %' THEN 'not_started'
    WHEN w.text LIKE 'Conversation % could not be continued:%' THEN 'no_conversation'
    WHEN w.text IN ('Its tmux server started anew.', 'Its window was closed.', 'The session ended without a result.',
        'Its pane is no longer this run''s: the link is dropped.', 'No activity for 60 minutes and no result from the agent.',
        'No result from the agent within an hour of Dispatcher''s request.')
      OR w.text LIKE 'The agent''s process ended:%' OR w.text LIKE 'Subagent % has been silent for 20 minutes%'
      OR w.text LIKE 'Not resumed after its tmux server started anew:%' OR w.text LIKE 'Its tmux server ended again within an hour%'
      OR w.text LIKE 'Its session closed with this task open%' THEN 'interrupted'
    ELSE 'unknown' END
  FROM (SELECT 1) LEFT JOIN events w ON w.rowid = (
    SELECT min(e.rowid) FROM events e WHERE e.task = m.task AND e.kind = 'why' AND e.author = m.author AND e.at = m.at AND e.rowid > m.rowid
      AND e.rowid < coalesce((SELECT min(n.rowid) FROM events n WHERE n.task = m.task AND n.kind = 'move' AND n.rowid > m.rowid), 9223372036854775807))))
WHERE m.kind = 'move' AND json_extract(m.data, '$.to') = 'FAILED' AND json_extract(m.data, '$.cause') IS NULL;
