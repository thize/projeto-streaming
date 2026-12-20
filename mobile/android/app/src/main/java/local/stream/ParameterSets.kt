package local.stream

import android.media.MediaFormat
import java.nio.ByteBuffer

// Feed MediaCodec exact dimensions and codec-specific data before queuing
// slices. Some emulators never adjust a guessed input size after configure.
internal class ParameterSets {
    companion object {
        fun keyFrame(data: ByteArray, hevc: Boolean = false): Boolean {
            var isHEVC = hevc
            var zeros=0
            for (i in 0 until data.lastIndex) {
                val value=data[i].toInt()
                if (value==0) { zeros++; continue }
                if (value==1 && zeros>=2) {
                    val header = data[i+1].toInt() and 255
                    if (header == 64 && data.getOrNull(i+2)?.toInt() == 1) isHEVC = true
                    if (if (isHEVC) (header shr 1) in 16..21 else (header and 31)==5) return true
                }
                zeros=0
            }
            return false
        }
    }
    private var vps = byteArrayOf()
    val hevc get() = vps.isNotEmpty()
    private var sps = byteArrayOf()
    private var pps = byteArrayOf()
    private var bits = byteArrayOf()
    private var pos = 0
    private fun read(n: Int): Int {
        require(pos + n <= bits.size * 8)
        var value = 0
        repeat(n) {
            val i = pos++
            value = (value shl 1) or ((bits[i/8].toInt() shr (7 - i%8)) and 1)
        }
        return value
    }
    private fun ue(): Int {
        var zeros = 0
        while (read(1) == 0) { require(++zeros < 24) }
        return (1 shl zeros) - 1 + read(zeros)
    }
    private fun dimensions(): Pair<Int,Int> {
        val offset = if (hevc) 6 else 5
        bits = sps.drop(offset).filterIndexed { i, b ->
            !(b == 3.toByte() && i >= 2 && sps[i+offset-1] == 0.toByte() && sps[i+offset-2] == 0.toByte())
        }.toByteArray()
        pos = 0
        if (hevc) {
            read(4)
            val layers = read(3)
            require(layers <= 6)
            read(1)
            // general_profile_tier_level and optional sublayer descriptors
            read(96)
            val flags = List(layers) { read(2) }
            if (layers > 0) read((8-layers)*2)
            for (flag in flags) {
                if (flag and 2 != 0) read(88)
                if (flag and 1 != 0) read(8)
            }
            require(ue() <= 15 && ue() == 1)
            var width = ue()
            var height = ue()
            require(width in 16..8192 && height in 16..8192)
            if (read(1) != 0) {
                width -= 2*(ue()+ue())
                height -= 2*(ue()+ue())
            }
            require(width >= 16 && height >= 16 && ue() == 0 && ue() == 0)
            return width to height
        }
        val profile = read(8)
        read(16); ue()
        if (profile !in listOf(66,77,88)) {
            require(ue() == 1 && ue() == 0 && ue() == 0) // 8-bit 4:2:0
            read(1)
            require(read(1) == 0)
        }
        ue()
        when (ue()) {
            0 -> ue()
            1 -> {
                read(1); ue(); ue()
                val count = ue()
                require(count <= 255)
                repeat(count) { ue() }
            }
        }
        ue(); read(1)
        var w = (ue()+1)*16
        var h = (ue()+1)*16
        require(read(1) == 1) // progressive
        read(1)
        if (read(1) != 0) {
            w -= (ue()+ue())*2
            h -= (ue()+ue())*2
        }
        require(w in 16..8192 && h in 16..8192)
        return w to h
    }
    fun parse(data: ByteArray): Pair<Int,Int>? {
        var zeros = 0
        var start = -1
        fun take(end: Int) {
            if (start < 0 || start >= end) return
            val header = data[start].toInt() and 255
            val vpsStart = header == 64 && end-start >= 3 && data[start+1].toInt()==1
            val kind = if (hevc || vpsStart) header shr 1 else header and 31
            if (if (hevc || vpsStart) kind !in 32..34 else kind !in 7..8) return
            if (kind == 32 && !vpsStart) return
            require(end-start <= 4096)
            val nal = byteArrayOf(0,0,0,1) + data.copyOfRange(start,end)
            when (kind) {
                32 -> if (!vps.contentEquals(nal)) {
                    vps = nal
                    sps = byteArrayOf()
                    pps = byteArrayOf()
                }
                7,33 -> sps = nal
                8,34 -> pps = nal
            }
        }
        for (i in data.indices) {
            if (data[i].toInt() == 0) { zeros++; continue }
            if (zeros >= 2 && data[i].toInt() == 1) { take(i-zeros); start = i+1 }
            zeros = 0
        }
        take(data.size)
        if (sps.isEmpty() || pps.isEmpty()) return null
        return dimensions()
    }
    fun format(data: ByteArray): MediaFormat? {
        val (w,h) = parse(data) ?: return null
        return MediaFormat.createVideoFormat(if (hevc) "video/hevc" else "video/avc",w,h).apply {
            if (hevc) setByteBuffer("csd-0",ByteBuffer.wrap(vps+sps+pps))
            else {
                setByteBuffer("csd-0",ByteBuffer.wrap(sps))
                setByteBuffer("csd-1",ByteBuffer.wrap(pps))
            }
            setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 4*1024*1024)
        }
    }
}
