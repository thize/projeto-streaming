package local.stream

import org.junit.Assert.assertEquals
import org.junit.Test

class TouchpadStrokeTest {
    private val frames = mutableListOf<Triple<Int,Int,Int>>()
    private val stroke = TouchpadStroke(2f, 2f) { b,x,y -> frames.add(Triple(b,x,y)) }
    private fun begin() = stroke.begin(5, 0f, 0f, 100L)
    private fun buttons(vararg expected: Int) = assertEquals(expected.toList(), frames.map { it.first })

    @Test fun singleAndTwoFingerTapsEmitOneClickEach() {
        begin()
        stroke.lift(5,155)
        for (first in listOf(5,9)) {
            begin()
            stroke.second(9,80f,30f,115)
            stroke.lift(first,130)
            stroke.hold()
            stroke.lift(if (first==5) 9 else 5,145)
        }
        buttons(1,0,2,0,2,0)
    }

    @Test fun secondaryMotionOrThirdFingerCancelsWithoutClicks() {
        begin()
        stroke.second(9,80f,30f,115)
        stroke.move(9,83f,30f)
        stroke.lift(9,120)
        stroke.lift(5,150)
        begin()
        stroke.second(9,80f,30f,115)
        stroke.second(10,50f,30f,120)
        stroke.lift(9,130)
        stroke.lift(5,150)
        buttons()
    }

    @Test fun motionAccumulatesAndNeverBecomesADrag() {
        begin()
        stroke.move(5,3f,0f)
        stroke.hold()
        stroke.move(5,3.4f,0f)
        stroke.move(5,3.8f,-0.8f)
        stroke.lift(5,180)
        assertEquals(listOf(Triple(0,6,0),Triple(0,1,-1),Triple(0,0,0)),frames)
    }

    @Test fun holdDragAndCancelReleaseExactlyOnce() {
        begin()
        stroke.hold()
        stroke.move(5,-4f,1f)
        stroke.cancel()
        stroke.cancel()
        stroke.hold()
        stroke.lift(5,600)
        assertEquals(listOf(Triple(1,0,0),Triple(1,-8,2),Triple(0,0,0)),frames)
    }

    @Test fun additionalTouchWhileDraggingOnlyReleases() {
        begin()
        stroke.hold()
        stroke.second(9,0f,1f,560)
        stroke.lift(9,570)
        stroke.lift(5,590)
        buttons(1,0)
    }

    @Test fun longTapStaleLiftAndInvalidCoordinatesDoNotClick() {
        begin()
        stroke.lift(5,370)
        begin()
        stroke.cancel()
        stroke.hold()
        stroke.lift(5,200)
        begin()
        stroke.move(5,Float.NaN,1f)
        stroke.lift(5,145)
        buttons()
    }
}
