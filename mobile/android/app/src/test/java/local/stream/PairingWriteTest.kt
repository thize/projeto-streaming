package local.stream

import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.FutureTask

class PairingWriteTest {
    @Test fun cancelBeforePrepare() {
        val write = PairingWrite()
        write.cancel()
        assertFalse(write.save({ error("keystore") }, { error("disk") }))
    }

    @Test fun cancelDuringEncryptionCannotPublish() {
        val write = PairingWrite()
        val started = CountDownLatch(1)
        val resume = CountDownLatch(1)
        val result = FutureTask {
            write.save({
                started.countDown()
                check(resume.await(3,TimeUnit.SECONDS))
                "encrypted"
            }, { error("unexpected write") })
        }
        Thread(result).start()
        assertTrue(started.await(3,TimeUnit.SECONDS))
        write.cancel()
        resume.countDown()
        assertFalse(result.get(3,TimeUnit.SECONDS))
    }

    @Test fun acceptedCommitRemainsVisibleAndCannotRepeat() {
        val write = PairingWrite()
        var saved = ""
        assertTrue(write.save({ "one" }, {
            saved = it
            write.cancel()
            true
        }))
        assertEquals("one",saved)
        saved = "renewed"
        write.cancel()
        assertFalse(write.save({ "two" }, { saved = it; true }))
        assertEquals("renewed",saved)
    }

    @Test fun failureIsNotAcknowledged() {
        assertFalse(PairingWrite().save({ "encrypted" }, { false }))
    }
}
