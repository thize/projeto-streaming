package local.stream
import org.junit.Assert.*
import org.junit.Test

class ParameterSetsTest {
    private fun bytes(s:String)=s.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
    // One solid-color x264 frame cropped to 1112 by 720.
    private val sps=bytes("000000016764001facd9404605be5f011000000300100000030320f1831960")
    private val pps=bytes("0000000168ebe3cb22")

    @Test fun croppedSize(){
        assertEquals(1112 to 720,ParameterSets().parse(sps+pps))
    }
    @Test fun separateHeaders(){
        val parser=ParameterSets()
        assertNull(parser.parse(sps))
        assertEquals(1112 to 720,parser.parse(pps))
    }
    @Test fun keyFrames(){
        assertTrue(ParameterSets.keyFrame(sps+pps+bytes("00000165")))
        assertTrue(ParameterSets.keyFrame(bytes("0000000125")))
        for(data in listOf(sps,pps,bytes("00000141"),bytes("000001"),byteArrayOf()))
            assertFalse(ParameterSets.keyFrame(data))
    }
    @Test fun truncatedHeader(){
        assertThrows(IllegalArgumentException::class.java){ParameterSets().parse(bytes("0000016764")+pps)}
    }
    @Test fun oversizedHeader(){
        assertThrows(IllegalArgumentException::class.java){ParameterSets().parse(sps+ByteArray(4097){7}+pps)}
    }

    private val vps=bytes("0000000140010c01ffff016000000300b0000003000003003f170240")
    private val hevcSps=bytes("00000001420101016000000300b0000003000003003fa005020171f2e205ee45914bff2e7f13fac05a8101010040")
    private val hevcPps=bytes("000000014401c072f05324")
    @Test fun hevcVideoToolbox(){
        val parser=ParameterSets()
        assertNull(parser.parse(vps))
        assertTrue(parser.hevc)
        assertNull(parser.parse(hevcSps))
        assertEquals(640 to 360,parser.parse(hevcPps))
    }
    @Test fun hevcRandomAccess(){
        assertTrue(ParameterSets.keyFrame(vps+hevcSps+hevcPps+bytes("0000012601")))
        assertTrue(ParameterSets.keyFrame(bytes("0000012a01"),true))
        assertFalse(ParameterSets.keyFrame(bytes("0000010201"),true))
    }
    @Test fun truncatedHevc(){
        assertThrows(IllegalArgumentException::class.java){ParameterSets().parse(vps+hevcSps.take(12).toByteArray()+hevcPps)}
    }
}
