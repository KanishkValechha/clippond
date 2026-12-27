package app.clippond.keyboard.emoji

/** Unicode's list, made by `android/emoji/build.py`. */
internal class EmojiList(
    val emoji: List<Emoji>,
    /** One emoji from each of the latest versions of Unicode. */
    val newest: List<String>,
) {
    companion object {
        fun parse(lines: List<String>): EmojiList {
            val emoji = ArrayList<Emoji>(2000)
            var group = EmojiGroup.SMILEYS
            for (line in lines.drop(1)) {
                if (line.startsWith('=')) {
                    group = EmojiGroup.valueOf(line.drop(1))
                } else {
                    val forms = line.split('\t')
                    emoji += Emoji(emoji.size, forms[0], group, forms.getOrNull(1), forms.getOrNull(2))
                }
            }
            return EmojiList(emoji, lines.first().split(' '))
        }
    }
}
