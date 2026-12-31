package dev.odest.some.youtube

import dev.odest.some.youtube.SkipSegment.Category
import org.junit.Assert.assertEquals
import org.junit.Test

class SponsorBlockTest {

    private fun video(id: String, vararg segments: String) =
        """{"videoID":"$id","segments":[${segments.joinToString(",")}]}"""

    private fun segment(start: Double, end: Double, category: String = "sponsor", action: String = "skip") =
        """{"segment":[$start,$end],"category":"$category","actionType":"$action","UUID":"x","videoDuration":600}"""

    @Test
    fun keepsOnlyTheRequestedVideo() {
        val body = "[${video("other", segment(1.0, 2.0))},${video("abc", segment(10.5, 20.25))}]"
        assertEquals(
            listOf(SkipSegment(10_500, 20_250, Category.SPONSOR)),
            SponsorBlock.parseSkipSegments(body, "abc"),
        )
    }

    @Test
    fun readsTheCategories() {
        val body = "[${video("abc", segment(30.0, 40.0, "interaction"), segment(10.0, 20.0, "selfpromo"))}]"
        assertEquals(
            listOf(
                SkipSegment(10_000, 20_000, Category.SELF_PROMOTION),
                SkipSegment(30_000, 40_000, Category.INTERACTION),
            ),
            SponsorBlock.parseSkipSegments(body, "abc"),
        )
    }

    @Test
    fun dropsOtherCategoriesActionsAndEmptySegments() {
        val body = "[${
            video(
                "abc",
                segment(1.0, 2.0, category = "intro"),
                segment(3.0, 4.0, action = "mute"),
                segment(5.0, 5.0),
            )
        }]"
        assertEquals(emptyList<SkipSegment>(), SponsorBlock.parseSkipSegments(body, "abc"))
    }

    @Test
    fun mergesTouchingSegmentsOfOneCategory() {
        val body = "[${video("abc", segment(10.0, 20.0), segment(15.0, 30.0), segment(30.0, 35.0), segment(50.0, 60.0))}]"
        assertEquals(
            listOf(
                SkipSegment(10_000, 35_000, Category.SPONSOR),
                SkipSegment(50_000, 60_000, Category.SPONSOR),
            ),
            SponsorBlock.parseSkipSegments(body, "abc"),
        )
    }

    @Test
    fun keepsSegmentsOfDifferentCategoriesSideBySide() {
        val body = "[${
            video("abc", segment(10.0, 20.0), segment(12.0, 15.0, "interaction"), segment(15.0, 30.0, "selfpromo"))
        }]"
        assertEquals(
            listOf(
                SkipSegment(10_000, 20_000, Category.SPONSOR),
                SkipSegment(20_000, 30_000, Category.SELF_PROMOTION),
            ),
            SponsorBlock.parseSkipSegments(body, "abc"),
        )
    }

    @Test
    fun skipsWhatFollowsWithoutAGapAtOnce() {
        val sponsor = SkipSegment(10_000, 20_000, Category.SPONSOR)
        val promotion = SkipSegment(20_000, 30_000, Category.SELF_PROMOTION)
        val later = SkipSegment(31_000, 40_000, Category.SPONSOR)
        val all = listOf(sponsor, promotion, later)
        assertEquals(listOf(sponsor, promotion), sponsor.withFollowing(all, emptySet()))
        assertEquals(listOf(promotion), promotion.withFollowing(all, emptySet()))
        assertEquals(listOf(sponsor), sponsor.withFollowing(all, setOf(promotion)))
    }
}
