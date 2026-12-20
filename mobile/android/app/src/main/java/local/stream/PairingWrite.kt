package local.stream

import java.util.concurrent.atomic.AtomicBoolean

/** A new pairing gets one commit. Cancel never waits for keystore or disk I/O. */
internal class PairingWrite {
    private val open = AtomicBoolean(true)

    fun cancel() { open.set(false) }

    fun save(prepare: () -> String, commit: (String) -> Boolean): Boolean {
        if (!open.get()) return false
        val value = prepare()
        // Once the writer wins, keep a successful registration visible for
        // explicit removal. A later cancel must never delete another record.
        return open.compareAndSet(true, false) && commit(value)
    }
}
