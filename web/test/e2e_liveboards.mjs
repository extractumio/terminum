// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The live runner's board suites (e2e_live.mjs): each runs on a page of its own and can run alone by its name.
import { liveBoardSignin } from "./e2e_livesignin.mjs";
import { liveCi } from "./e2e_liveci.mjs";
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
import { liveDispatcher } from "./e2e_livedispatcher.mjs";
import { liveDispatcherReal } from "./e2e_livedispatcherreal.mjs";
import { liveBackground } from "./e2e_livebackground.mjs";
import { liveArchived } from "./e2e_livearchived.mjs";
import { liveWaitingRun } from "./e2e_livewaiting.mjs";
import { liveHub } from "./e2e_livehub.mjs";
import { liveHistory, liveHistoryPhone } from "./e2e_livehistory.mjs";
import { liveFolded, liveSchedules } from "./e2e_liveschedules.mjs";
import { liveNoStart } from "./e2e_livenostart.mjs";
import { liveQueue } from "./e2e_livequeue.mjs";
import { liveAuto, livePrerequisite } from "./e2e_liveauto.mjs";
import { liveIconKeys } from "./e2e_liveiconkeys.mjs";
import { liveRaise } from "./e2e_livelistplace.mjs";

const edge = (part) => (p, o) => liveBoardEdge(p, { ...o, part });
/** The board's suites in their order, by the name a run starts one alone with (the full run's retry): each on a page of its own */
export const BY_NAME = { liveNotes, liveHub, liveBoard, liveBoardSort, liveBoardEdge0: edge(0), liveBoardEdge1: edge(1), liveBoardSessions, liveBoardAgents,
  liveBoardBusy, liveBoardSignin, liveBoardTasks, liveBoardIds, liveBoardAttrs, liveDispatcher, liveBackground, liveArchived, liveHistory, liveFolded,
  liveSchedules, liveNoStart, liveQueue, liveAuto, livePrerequisite, liveMain, liveIconKeys, liveWaitingRun, liveRaise, liveCi };
export const BOARDS = Object.keys(BY_NAME).filter((n) => n !== "liveNotes");
export { liveBoardSignin, liveBoardSort, liveBoardPhone, liveBoardScale, liveBoardSessionsPhone, liveBoardAgents, liveIncidents, liveMain, liveBoardBusy, liveBoardTasks, liveBoardIds, liveBoardAttrs, liveDispatcher, liveDispatcherReal, liveBackground, liveArchived, liveWaitingRun, liveHistory, liveHistoryPhone, liveFolded, liveSchedules, liveNoStart, liveQueue, liveAuto, livePrerequisite, liveIconKeys };
