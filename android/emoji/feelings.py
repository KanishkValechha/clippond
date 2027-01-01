"""Words that people type and the emoji they mean by them, written for Clippond.

Unicode's own keywords leave these to a dozen faces at once, or don't have them. They come first
in the suggestions above the keys and in the search.
Each line: emoji | any language | en | de | fr | es | it | pt | hi_Latn. The best emoji comes first.
Without an emoji, the word means none in that language, even if it does in English: "sun" is "listen" in Hindi.
"""

TABLE = """
🙂 | :) :-) | | | | | | |
😊 😄 | ^^ | happy glad | glücklich froh | heureux heureuse content contente | feliz contento contenta | felice contento contenta | feliz contente | khush khushi
😄 | :D :-D =D | | | | | | |
😉 | ;) ;-) | wink | zwinker | | guiño | | |
😛 | :P :-P | | | | | | |
🙁 | :( :-( | | | | | | |
😢 😭 | :'( | sad crying cry | traurig weinen weine | triste pleurer pleure | triste llorar lloro | triste piangere piango | triste chorar choro | rona udaas udas dukhi
😮 😲 | :O :o | wow whoa surprised | wow krass überrascht | waouh wow surpris surprise | guau wow sorprendido | wow caspita sorpreso sorpresa | uau nossa surpreso surpresa |
😆 😂 | xD | | | | | | |
😂 🤣 | lol lmao rofl haha hahaha | funny hilarious | lustig witzig | mdr ptdr drôle marrant | jaja jajaja gracioso divertido | ahah ahahah divertente | kkk kkkk rsrs engraçado | mazedaar mazedar mazak mazaak
❤️ 🥰 😍 | <3 | love | liebe | amour | amor | amore | amor | pyaar pyar ishq mohabbat
❤️ 💕 💖 | | heart hearts | herz herzen | cœur cœurs | corazón corazones | cuore cuori | coração corações | dil
😘 💋 | :* xoxo | kiss kisses | kuss küsse küsschen | bisou bisous | beso besos | bacio baci | beijo beijos |
🤗 🫂 | | hug hugs | umarmung umarme | câlin câlins | abrazo abrazos | abbraccio abbracci | abraço abraços | jhappi
😠 😡 | | angry mad furious | wütend sauer böse | fâché fâchée colère énervé | enfadado enfadada enojado enojada furioso | arrabbiato arrabbiata furioso | zangado zangada raiva | gussa naraz naraaz
😴 🥱 | zzz | tired sleepy sleep | müde schlafen | fatigué fatiguée dormir | cansado cansada sueño dormir | stanco stanca sonno dormire | cansado cansada sono dormir | neend nind
😎 | | cool | cool | cool | genial guay | figo fico | legal | mast jhakaas
😔 🙏 | | sorry | sorry entschuldigung | désolé désolée pardon | perdón disculpa | scusa scusami | desculpa desculpe | maaf maafi
🙏 😊 | | thanks thank thx | danke dankeschön | merci | gracias | grazie | obrigado obrigada | shukriya dhanyavaad dhanyavad
🙏 | | please pray | bitte | prière | rezar | prego pregare | rezar | namaste namaskar pranam
👍 👌 | +1 ok | okay yes yep | okay | oui ouais | vale | | beleza | theek thik haan
👎 🙅 | -1 | nope | nö | | | | |
👋 | | hi hello hey bye goodbye | hallo hi tschüss | salut bonjour coucou | hola adiós | ciao salve | oi olá tchau | alvida
👏 | | bravo applause clap | bravo applaus | bravo applaudir | bravo aplauso | bravo brava applausi | parabéns aplausos | shabash shabaash wah
🎉 🥳 | | congrats congratulations party celebrate | glückwunsch party feier feiern | félicitations bravo fête | felicidades enhorabuena fiesta | congratulazioni auguri festa | festa | badhai badhaai mubarak
🎂 🎉 🎈 | | birthday bday | geburtstag | anniversaire | cumpleaños cumple | compleanno | aniversário niver | janamdin janmdin
💪 | | strong strength gym workout | stark kraft training | fort force muscu | fuerte fuerza gimnasio | forte forza palestra | forte força academia | taakat taqat himmat
🔥 | | fire lit | feuer | feu | fuego | fuoco | fogo | aag
💯 | 100 | perfect | perfekt | parfait parfaite | perfecto perfecta | perfetto perfetta | perfeito perfeita |
🤞 🍀 | | luck | glück daumen | chance | suerte | fortuna | sorte | kismat
🤔 | | hmm thinking | hm hmm | hmm | hmm | hmm | hmm | soch
🤷 | | idk dunno whatever | keineahnung egal | jsp | nosé | boh | seilá | patanahi
🤦 | | facepalm | | | | | |
🙄 | | eyeroll | augenrollen | | | | |
😱 😨 | | omg scared fear shocked | angst schock | peur choqué | miedo susto | paura spavento | medo susto | darr
😅 | | phew oops | puh ups | oups ouf | uf ups | uff ops | ufa ops |
😳 | | embarrassed awkward | peinlich | gêné gênant | vergüenza | imbarazzo | vergonha | sharam
🤢 🤮 | | sick gross yuck | übel eklig | beurk nausée | asco náuseas | schifo nausea | nojo enjoo | chhi ganda gandi
🤒 😷 | | ill fever flu | krank fieber grippe | malade fièvre grippe | enfermo enferma fiebre gripe | malato malata febbre influenza | doente febre gripe | bimar beemar bukhar bukhaar
🥵 ☀️ | | hot | heiß | chaud | calor | caldo | calor | garmi garam
🥶 ❄️ | | cold freezing | kalt | froid | frío | freddo | frio | thand thandi sardi
🤯 | | mindblown | | | | | |
🤫 | | shh secret | psst geheim geheimnis | chut secret | secreto | segreto | segredo | chup raaz
😈 | | naughty evil | teuflisch | diable | diablo travieso | diavolo | diabo | shaitan shaitaan
💔 | | heartbroken heartbreak | herzschmerz liebeskummer | | desamor | | |
☀️ 😎 | | sun sunny | sonne sonnig | soleil ensoleillé | sol soleado | sole soleggiato | sol ensolarado | dhoop suraj sooraj
🌧️ ☔ | | rain rainy | regen | pluie | lluvia | pioggia | chuva | baarish barish
❄️ ☃️ | | snow | schnee | neige | nieve | neve | neve | barf
🌙 😴 | | night goodnight | nacht | nuit | noche | notte | noite | raat
🌅 ☀️ | | morning | | matin | | mattina buongiorno | manhã | subah
🏖️ ☀️ | | beach holiday vacation | strand urlaub | plage vacances | playa vacaciones | spiaggia vacanza vacanze | praia férias | chhutti chutti
☕ | | coffee | kaffee | café | café | caffè | café |
🍵 🫖 | | tea | tee | thé | té | tè | chá |
☕ 🫖 | | | | | | | | chai
🍺 🍻 | | beer | bier | bière | cerveza | birra | cerveja | daaru daru sharab
🥂 🍻 | | cheers | prost | santé | salud | salute | saúde |
🍷 | | wine | wein | vin | vino | vino | vinho |
😋 🍽️ | | yummy delicious hungry | lecker hunger | miam délicieux faim | delicioso hambre | delizioso fame | delícia delicioso fome | bhookh bhukh swadisht
🍽️ | | dinner lunch | abendessen mittagessen | dîner déjeuner | cena almuerzo | cena pranzo | jantar almoço | khana khaana
🥐 ☕ | | breakfast | frühstück | | desayuno | colazione | | nashta naashta
🚗 🚙 | | car | auto | voiture | coche carro | macchina auto | carro | gaadi gadi
✈️ | | plane flight airplane travel trip | flugzeug flug reise | avion vol voyage | avión vuelo viaje | aereo volo viaggio | avião voo viagem | safar yatra
🚲 | | bike bicycle | fahrrad rad | vélo | bici bicicleta | bici bicicletta | bici bicicleta | cycle
🏠 🏡 | | home house | haus zuhause | maison | casa | casa | casa | ghar
💼 💻 | | work job | arbeit | travail boulot | trabajo | lavoro | trabalho | kaam naukri
🏫 📚 | | school | schule | école | escuela colegio | scuola | escola |
📚 📖 | | book books reading study | buch bücher lesen lernen | livre livres lire | libro libros leer estudiar | libro libri leggere studiare | livro livros ler estudar | kitab kitaab padhai
💰 🤑 | | money | geld | argent | dinero | soldi | dinheiro | paisa paise
📞 📱 | | phone | anruf telefon handy | appel téléphone | llamada teléfono móvil | chiamata telefono cellulare | ligação telefone celular |
🎵 🎶 | | music song | musik lied | musique chanson | música canción | musica canzone | música canção | gaana gana gaane
💃 🕺 | | dance dancing | tanzen tanz | danser danse | bailar baile | ballare ballo | dançar dança | naach
⚽ | | football soccer | fußball | foot football | fútbol | calcio | futebol |
🏃 | | running jogging | joggen | courir | correr | correre corsa | correr corrida | bhaago
🎁 | | gift present | geschenk | cadeau | regalo | regalo | presente | tohfa
🎄 🎅 | | christmas xmas | weihnachten | noël | navidad | natale | natal |
🎃 👻 | | halloween | halloween | halloween | halloween | halloween | halloween |
🐶 🐕 | | dog doggy | hund | chien | perro | cane | cachorro cão | kutta
🐱 🐈 | | cat kitty | katze | chat | gato | gatto | gato | billi
👶 | | baby | baby | bébé | bebé | bimbo neonato | bebê | baccha bachcha
🚀 | | rocket launch | rakete | fusée | cohete | razzo | foguete |
✅ ✔️ | | done | erledigt fertig | fini | listo | | pronto | khatam
⏰ ⏳ | | hurry deadline | eilig | retard | prisa | ritardo | atrasado | jaldi
💩 | | poop shit crap | kacke scheiße | caca merde | caca mierda | cacca merda | cocô merda |
🪔 🎆 | | | | | | | | diwali deepavali
 | | | | | | | | hi sun diya sari door ant pine sake
🎨 🌈 | | | | | | | | holi
🏏 | | | | | | | | cricket
🧿 | | | | | | | | nazar
🌹 | | | | | | | | gulab gulaab
🌸 💐 | | | | | | | | phool
💍 👰 | | | | | | | | shaadi shadi
👑 | | | | | | | | raja rani
💧 | | | | | | | | paani pani
🥛 | | | | | | | | doodh
🌍 | | | | | | | | duniya
🌛 🌙 | | | | | | | | chaand
🌳 | | | | | | | | ped
"""

LANGUAGES = ["any", "en", "de", "fr", "es", "it", "pt", "hi_Latn"]


def words(language):
    """Word to emoji, the best one first."""
    found = {}
    for line in TABLE.strip().splitlines():
        emoji, *columns = line.split("|")
        assert len(columns) == len(LANGUAGES), line
        columns = dict(zip(LANGUAGES, columns))
        mine = columns.get(language, "").split()
        if language == "en":
            mine += columns.get("any", "").split()
        for word in mine:
            found.setdefault(word.lower(), []).extend(emoji.split())
    return found
