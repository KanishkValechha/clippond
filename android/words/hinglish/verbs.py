"""Every regular form of the everyday Hindi verbs, as the corpora are too small to have them all. Written for Clippond."""

AFTER_CONSONANT = """
    कर बोल देख सुन सोच समझ मिल चल निकल पढ़ लिख खेल बैठ उठ रुक रोक रख भेज खरीद बेच पूछ पकड़ छोड़ मार मर गिर तोड़ टूट जोड़ बन
    पहुंच घूम मान चाह बदल हंस भूल जीत हार सक पड़ चुक रह ढूंढ सीख नाच थक पहन उतर उतार चढ़ भाग दौड़ कूद घुस जल उड़ बच भर खोल
    खुल काट कट पक पिघल लड़ झगड़ लग लौट कह सह बह फेंक खींच डर डाल धड़क संभल फंस अटक निकाल पाल टाल संभाल जाग सूख चमक चिपक
    छुप छिप झुक ठहर तैर दब पलट पटक फिसल फैल बांट बांध बिगड़ बिगाड़ भटक भड़क मांग मुड़ रगड़ लटक लिपट सुधर सुलझ हट हिल जान पहचान
    गुज़र गुज़ार चख चुन चूम जम झेल टपक तरस नाप नोच फट बरस बुझ महक मचल मिट रंग रच लूट सज सरक सुधार हांक
"""
AFTER_VOWEL = """
    आ जा खा पा ला गा बता बना दिला दिखा सुना समझा मिला चला पढ़ा लिखा खिला पिला बैठा उठा हटा भगा घुमा बुला रुला हंसा डरा जला
    उड़ा बचा लगा करा करवा बनवा लगवा दिलवा मनवा भिजवा कटवा छुपा छिपा जगा नहा चुरा घबरा शरमा सजा सता सुला पका मना हरा गिरा
    फैला बढ़ा घटा बदलवा पहुंचा सिखा दबा मिटा फंसा भुला टकरा निभा लौटा कमा
"""

# How often each ending is used, among all forms of a verb.
CONSONANT_ENDINGS = """
    - 9, ता 9, ती 5, ते 8, ना 11, ने 11, नी 4, ो 8, ा 7, ी 5, े 7, ें 4, ूं 4, ूंगा 4, ूंगी 2.5, ेगा 4, ेगी 2.5, ेंगे 4, ोगे 2.5,
    ोगी 1, कर 3, के 4, िए 2, िये 1, ेंगी .5, ियेगा .4, िएगा .4, ीं .3, वाना .3, वाओ .3, वाया .3, नेवाला .1
"""
VOWEL_ENDINGS = """
    - 9, ता 8, ती 5, ते 8, ना 11, ने 11, नी 4, ओ 9, या 9, यी 4, ई 4, ये 3, ए 6, एं 3, येंगे 1, ऊं 4, ऊंगा 4, ऊंगी 2.5, एगा 4,
    एगी 2.5, एंगे 3, ओगे 2.5, ओगी 1, कर 3, के 4, इए 2, इये 1, इएगा .4, एंगी .5
"""
# These say it in another way: किया, गया.
IRREGULAR = {"करा", "करी", "जाया", "जाई", "जायी"}

# For forms that nobody used, less than what the others make likely.
UNSEEN = 0.6


def read_endings(text):
    pairs = [part.split() for part in text.split(",")]
    total = sum(float(n) for _, n in pairs)
    return {ending.strip("-"): float(n) / total for ending, n in pairs}


def forms(counts):
    """How often each form should come up, judged by how often the other forms of its verb do."""
    expected = {}
    for stems, endings in (AFTER_CONSONANT, CONSONANT_ENDINGS), (AFTER_VOWEL, VOWEL_ENDINGS):
        endings = read_endings(endings)
        for stem in stems.split():
            seen = [counts.get(stem + ending, 0) for ending in endings]
            # A form may also be another word that is much more common.
            verb = max(sum(seen) - 0.3 * max(seen), 3)
            for ending, share in endings.items():
                form = stem + ending
                if form not in IRREGULAR:
                    expected[form] = max(expected.get(form, 0), UNSEEN * verb * share)
    return expected
