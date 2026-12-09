package app.opendisplay.android.video

/**
 * Says when the panel rate vote (see [PanelRate]) should stand: only while
 * the picture moves.
 *
 * The sender sends only frames that changed, so a still desktop sends none,
 * and a standing vote would pin the panel at its fast rate where Android
 * otherwise lets it idle. Frames that follow each other closely are motion;
 * half a second without such a pair is a still picture. A lone frame (the
 * menu bar clock, a keystroke, a caret that blinks without fading) is not
 * motion: it neither starts the vote nor keeps it once the motion before it
 * is over.
 *
 * macOS fades its own text caret, so a focused text field sends about 47
 * small frames a second (measured). That is motion by this rule, and Android
 * runs the panel at 120 Hz for such a stream with or without the vote.
 *
 * Same rule and the same numbers as the iOS receiver's `PanelRateHold`.
 * Pure Kotlin, so it is unit tested with a stand-in clock. Any thread.
 */
class PanelRateHold(private val nowMs: () -> Long = android.os.SystemClock::elapsedRealtime) {
    private var lastFrameAt: Long? = null
    private var lastMotionAt: Long? = null

    /** The picture moves right now, as far as the frames seen so far say. */
    @get:Synchronized
    var isMoving = false
        private set

    /**
     * A frame was shown. True when it turns a still picture into a moving
     * one: the caller then votes and starts checking [isStillNow].
     */
    @Synchronized
    fun noteFrame(): Boolean {
        val now = nowMs()
        val isMotion = lastFrameAt?.let { now - it <= MOTION_GAP_MS } ?: false
        lastFrameAt = now
        if (isMotion) lastMotionAt = now
        if (isMoving || !isMotion) return false
        isMoving = true
        return true
    }

    /**
     * The idle check, every [IDLE_CHECK_MS] while the picture moves. True
     * once it is still (again): the caller takes the vote back and stops
     * checking until [noteFrame] reports motion.
     */
    @Synchronized
    fun isStillNow(): Boolean {
        // Motion, not any frame: one changed frame every half second must
        // not hold the vote.
        val last = lastMotionAt
        if (isMoving && (last == null || nowMs() - last >= IDLE_AFTER_MS)) isMoving = false
        return !isMoving
    }

    /** The stream ended: the next one starts as a still picture. */
    @Synchronized
    fun reset() {
        isMoving = false
        lastFrameAt = null
        lastMotionAt = null
    }

    companion object {
        /** Two frames no further apart than this are motion (7 fps and up). */
        const val MOTION_GAP_MS = 150L
        /** No motion for this long is a still picture. */
        const val IDLE_AFTER_MS = 500L
        /** How often a moving picture is checked for that. */
        const val IDLE_CHECK_MS = 250L
    }
}
