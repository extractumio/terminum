// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The live runner's board suites (e2e_live.mjs): each runs on a page of its own and can run alone by its name.
import { liveBoardSignin } from "./e2e_livesignin.mjs";
import { liveNotes } from "./e2e_livenotes.mjs";
import { liveBoardSort } from "./e2e_liveboardsort.mjs";
import { liveBoard, liveBoardPhone } from "./e2e_liveboard.mjs";
import { liveBoardEdge, liveBoardScale } from "./e2e_liveboardedge.mjs";
import { liveBoardSessions, liveBoardSessionsPhone } from "./e2e_liveboardsession.mjs";
import { liveBoardAgents, liveIncidents } from "./e2e_liveboardagents.mjs";
import { liveMain } from "./e2e_livemain.mjs";
import { liveBoardBusy } from "./e2e_liveboardbusy.mjs";
import { liveBoardTasks } from "./e2e_liveboardtasks.mjs";
import { liveBoardIds } from "./e2e_liveboardids.mjs";
import { liveBoardAttrs } from "./e2e_liveattrs.mjs";
import { liveDispatcher, liveDispatcherReal } from "./e2e_livedispatcher.mjs";
import { liveBackground } from "./e2e_livebackground.mjs";
import { liveArchived } from "./e2e_livearchived.mjs";
import { liveWaitingRun } from "./e2e_livewaiting.mjs";
import { liveHistory, liveHistoryPhone } from "./e2e_livehistory.mjs";
import { liveFolded, liveSchedules } from "./e2e_liveschedules.mjs";
import { liveQueue } from "./e2e_livequeue.mjs";
import { liveAuto, livePrerequisite } from "./e2e_liveauto.mjs";
import { liveIconKeys } from "./e2e_liveiconkeys.mjs";
import { liveRaise } from "./e2e_livelistplace.mjs";

/** The board's suites, each on a page of its own */
export const BOARDS = [liveBoard, liveBoardSort, ...[0, 1].map((part) => Object.defineProperty((p, o) => liveBoardEdge(p, { ...o, part }), "name", { value: `liveBoardEdge${part}` })),
  liveBoardSessions, liveBoardAgents, liveBoardBusy, liveBoardSignin, liveBoardTasks, liveBoardIds, liveBoardAttrs, liveDispatcher, liveBackground, liveArchived, liveHistory,
  liveFolded, liveSchedules, liveQueue, liveAuto, livePrerequisite, liveMain, liveIconKeys, liveWaitingRun, liveRaise];
export const BY_NAME = Object.fromEntries([liveNotes, ...BOARDS].map((s) => [s.name, s]));
export { liveBoardSignin, liveNotes, liveBoardSort, liveBoard, liveBoardPhone, liveBoardEdge, liveBoardScale, liveBoardSessions, liveBoardSessionsPhone, liveBoardAgents, liveIncidents, liveMain, liveBoardBusy, liveBoardTasks, liveBoardIds, liveBoardAttrs, liveDispatcher, liveDispatcherReal, liveBackground, liveArchived, liveWaitingRun, liveHistory, liveHistoryPhone, liveFolded, liveSchedules, liveQueue, liveAuto, livePrerequisite, liveIconKeys };
