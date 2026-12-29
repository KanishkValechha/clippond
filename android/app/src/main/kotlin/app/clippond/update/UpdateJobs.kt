package app.clippond.update

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import app.clippond.app
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.job
import kotlinx.coroutines.launch

/** What is done without being asked. Android chooses the moment, and starts us for it if need be. */
class UpdateJobs : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        val updater = app.updater
        // It is noted before it starts, or it could be done before that.
        val work = app.scope.launch(start = CoroutineStart.LAZY) {
            var again = false
            when (params.jobId) {
                LOOK -> updater.look(asked = false)
                FETCH -> again = updater.fetchByItself()
                INSTALL -> updater.installByItself()
            }
            running.remove(params.jobId, coroutineContext.job)
            jobFinished(params, again)
            if (!again) updater.plan()
        }
        running[params.jobId] = work
        work.start()
        return true
    }

    /** The network is gone, or somebody uses the phone again. It goes on later. */
    override fun onStopJob(params: JobParameters): Boolean {
        running.remove(params.jobId)?.cancel()
        return true
    }

    companion object {
        private const val LOOK = 1
        private const val FETCH = 2
        private const val INSTALL = 3

        private val running = ConcurrentHashMap<Int, Job>()

        /**
         * `lookInMs` is null if we may not look. What Android has planned already is still right when the app starts,
         * and may be the very thing that it has just started the app for.
         */
        fun plan(context: Context, lookInMs: Long?, plan: Plan, isStart: Boolean) {
            val jobs = context.getSystemService(JobScheduler::class.java)
            fun job(id: Int, wanted: Boolean, conditions: JobInfo.Builder.() -> Unit) {
                if (!wanted) return jobs.cancel(id)
                // Android would end it to plan it anew. It plans again itself when it is done.
                if (running.containsKey(id) || isStart && jobs.getPendingJob(id) != null) return
                val service = ComponentName(context, UpdateJobs::class.java)
                jobs.schedule(JobInfo.Builder(id, service).setPersisted(true).apply(conditions).build())
            }
            job(LOOK, lookInMs != null) {
                setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                setMinimumLatency(lookInMs?.coerceAtLeast(0) ?: 0)
            }
            job(FETCH, plan.fetch) {
                setRequiredNetworkType(JobInfo.NETWORK_TYPE_UNMETERED)
                setBackoffCriteria(TimeUnit.MINUTES.toMillis(15), JobInfo.BACKOFF_POLICY_EXPONENTIAL)
            }
            job(INSTALL, plan.install) {
                setRequiresDeviceIdle(true)
                // If the moment turns out to be bad, the next one is not right away.
                setMinimumLatency(TimeUnit.MINUTES.toMillis(15))
            }
        }
    }
}
