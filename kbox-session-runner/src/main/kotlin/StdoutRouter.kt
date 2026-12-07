package dev.kbox.session.runner

import java.io.ByteArrayOutputStream
import java.io.OutputStream

/**
 * A permanent replacement for `System.out`. It is installed once at process start and never swapped:
 * code may keep a `System.out` reference across steps, and output from other threads during a step
 * must land in that step. Writes go to the active [capture] buffer, or to [fallback] when none is active.
 */
class StdoutRouter(private val fallback: OutputStream) : OutputStream() {

    private val lock = Any()
    private var capture: ByteArrayOutputStream? = null

    /**
     * Runs [block] with a fresh capture buffer active and returns its value with everything written meanwhile.
     * Captures do not nest.
     */
    fun <T> capture(block: () -> T): Captured<T> {
        val buffer = ByteArrayOutputStream()
        synchronized(lock) {
            check(capture == null) { "A stdout capture is already active" }
            capture = buffer
        }
        val value = try {
            block()
        } finally {
            synchronized(lock) { capture = null }
        }
        return Captured(value, synchronized(lock) { buffer.toString(Charsets.UTF_8) })
    }

    override fun write(b: Int): Unit = synchronized(lock) {
        (capture ?: fallback).write(b)
    }

    override fun write(b: ByteArray, off: Int, len: Int): Unit = synchronized(lock) {
        (capture ?: fallback).write(b, off, len)
    }

    override fun flush(): Unit = synchronized(lock) {
        if (capture == null) fallback.flush()
    }
}

/** The result of [StdoutRouter.capture]: the block's value and the text it wrote to stdout. */
data class Captured<T>(val value: T, val text: String)
