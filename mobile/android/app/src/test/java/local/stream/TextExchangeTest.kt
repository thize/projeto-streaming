package local.stream

import org.junit.Assert.*
import org.junit.Test

class TextExchangeTest {
    private fun session() = TextExchange(true).apply { permission(true); connect() }

    @Test fun approvalRequiresRequestAndTimelyGrant() {
        val absent = TextExchange(false).apply { permission(true); connect() }
        val late = TextExchange(true).apply { connect(); permission(true) }
        val denied = TextExchange(true).apply { permission(false); permission(true); connect() }
        val pending = TextExchange(true).apply { permission(true) }
        for (s in listOf(absent,late,denied,pending)) {
            assertFalse(s.available())
            assertNull(s.open())
            assertFalse(s.receive("ignored".encodeToByteArray()))
        }
    }

    @Test fun invalidUtf8NulAndOversizedInputNeverReplaceThePreview() {
        val s = session()
        assertTrue(s.receive("mensagem".encodeToByteArray()))
        val dialog = s.open()!!
        for (invalid in listOf(byteArrayOf(),byteArrayOf(97,0,98),byteArrayOf(0xc0.toByte(),0xaf.toByte()),
            byteArrayOf(0xf0.toByte(),0x90.toByte()),ByteArray(16385){65})) {
            assertFalse(s.receive(invalid))
            assertEquals("mensagem",s.preview(dialog))
        }
    }

    @Test fun sizeUsesUtf8BytesNotCodeUnitsAndRejectsUnpairedSurrogates() {
        val s = session()
        val review = s.open()!!
        for (bad in listOf("", "ok\u0000", "\uD800", "\uDC00", "x".repeat(16385), "😀".repeat(4096)+"a")) {
            assertNull(TextExchange.encode(bad))
            assertFalse(s.send(review,bad){ error("Unexpected send") })
        }
        for (exact in listOf("x".repeat(16384), "á".repeat(8192), "😀".repeat(4096))) {
            val bytes = TextExchange.encode(exact)!!
            assertEquals(16384,bytes.size)
            assertTrue(s.receive(bytes))
            assertEquals(exact,s.take(s.open()!!))
        }
        val valid = s.open()!!
        assertTrue(s.send(valid,"a"){ it.contentEquals(byteArrayOf(97)) })
    }

    @Test fun staleCopyOrDiscardCannotConsumeAReplacementEvenWithSameContent() {
        for (newText in listOf("other","same")) {
            val s = session()
            s.receive("same".encodeToByteArray())
            val old = s.open()!!
            assertEquals("same",s.preview(old))
            s.receive(newText.encodeToByteArray())
            assertTrue(s.changed(old))
            assertNull(s.take(old))
            assertTrue(s.unread())
            val fresh = s.open()!!
            s.dismiss(old)
            assertEquals(newText,s.take(fresh))
            assertNull(s.take(fresh))
            assertFalse(s.unread())
        }
    }

    @Test fun pauseClearsPreviewRejectsLateActionsAndIgnoresNewText() {
        val s = session()
        s.receive("first".encodeToByteArray())
        val old = s.open()!!
        s.pause(true)
        assertFalse(s.receive("hidden".encodeToByteArray()))
        assertNull(s.open())
        s.pause(false)
        assertNull(s.take(old))
        assertFalse(s.send(old,"draft"){ error("Unexpected send") })
        assertFalse(s.unread())
        assertNull(s.preview(s.open()!!))
        assertTrue(s.receive("after".encodeToByteArray()))
    }

    @Test fun revocationIsFinalAndLateActionsCannotCrossSessions() {
        val old = session()
        val next = session()
        old.receive("first".encodeToByteArray())
        val review = old.open()!!
        old.permission(false)
        old.permission(true)
        old.pause(false)
        assertFalse(old.available())
        assertFalse(old.unread())
        assertFalse(old.receive("late".encodeToByteArray()))
        next.receive("second".encodeToByteArray())
        val current = next.open()!!
        for (s in listOf(old,next)) {
            assertNull(s.take(review))
            assertFalse(s.send(review,"draft"){ error("Unexpected send") })
        }
        assertEquals("second",next.take(current))
        next.revoke()
        assertFalse(next.available())
    }

    @Test fun failedSendCanRetryButDismissedAndSuccessfulReviewsCannotSend() {
        val s = session()
        val stale = s.open()!!
        s.dismiss(stale)
        assertFalse(s.send(stale,"draft"){ error("Unexpected send") })
        val current = s.open()!!
        assertFalse(s.send(current,"test"){ false })
        assertTrue(s.send(current,"test"){ it.decodeToString() == "test" })
        assertFalse(s.send(current,"test"){ error("Duplicate") })
    }
}
