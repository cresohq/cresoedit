package dev.creso.edit.session

import dev.creso.edit.api.ApiException
import dev.creso.edit.logic.RoutineAction
import dev.creso.edit.logic.SendGuard
import kotlinx.coroutines.launch

/** The buttons of a routine. */
class RoutineActions(private val session: ComputerSession) {
    /**
     * Presses on their way, so a double tap does not count twice. Another action of the same
     * routine still goes out: Stop must work while Pause waits for its answer.
     */
    private val busy = mutableSetOf<Pair<String, RoutineAction>>()

    fun open(workspace: String, routine: String?) {
        session.routineForm = RoutineForm(session, workspace, routine)
    }

    fun act(workspace: String, routine: String, action: RoutineAction) {
        if (action == RoutineAction.Edit) return open(workspace, routine)
        val press = routine to action
        if (!busy.add(press)) return
        val requestId = SendGuard.newRequestId()
        session.env.scope.launch {
            try {
                SendGuard.sendWithRetry { send(workspace, routine, action, requestId) }
            } catch (error: ApiException) {
                when {
                    error.status == 401 -> session.markRevoked()
                    // Deleted already, here or elsewhere: that is what was asked for.
                    action == RoutineAction.Delete && error.code == "gone" -> Unit
                    else -> session.env.toasts.error(routineProblem(error))
                }
            } finally {
                busy.remove(press)
            }
            session.reloadUnlessLive(workspace)
        }
    }

    private suspend fun send(workspace: String, routine: String, action: RoutineAction, requestId: String) {
        val api = session.api
        when (action) {
            RoutineAction.Run -> api.runRoutine(workspace, routine, requestId)
            RoutineAction.Delete -> api.deleteRoutine(workspace, routine)
            else -> api.controlRoutine(workspace, routine, action.name.lowercase())
        }
    }
}
