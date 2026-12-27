"""Words that people type and the emoji they mean by them, written for Clippond.

Unicode's own keywords leave these to a dozen faces at once, or don't have them. They come first
in the suggestions above the keys and in the search.
Each line: emoji | any language | en | de | fr | es | it | pt. The best emoji comes first.
"""

TABLE = """
🙂 | :) :-) | | | | | |
😊 😄 | ^^ | happy glad | glücklich froh | heureux heureuse content contente | feliz contento contenta | felice contento contenta | feliz contente
😄 | :D :-D =D | | | | | |
😉 | ;) ;-) | wink | zwinker | | guiño | |
😛 | :P :-P | | | | | |
🙁 | :( :-( | | | | | |
😢 😭 | :'( | sad crying cry | traurig weinen weine | triste pleurer pleure | triste llorar lloro | triste piangere piango | triste chorar choro
😮 😲 | :O :o | wow whoa surprised | wow krass überrascht | waouh wow surpris surprise | guau wow sorprendido | wow caspita sorpreso sorpresa | uau nossa surpreso surpresa
😆 😂 | xD | | | | | |
😂 🤣 | lol lmao rofl haha hahaha | funny hilarious | lustig witzig | mdr ptdr drôle marrant | jaja jajaja gracioso divertido | ahah ahahah divertente | kkk kkkk rsrs engraçado
❤️ 🥰 😍 | <3 | love | liebe | amour | amor | amore | amor
❤️ 💕 💖 | | heart hearts | herz herzen | cœur cœurs | corazón corazones | cuore cuori | coração corações
😘 💋 | :* xoxo | kiss kisses | kuss küsse küsschen | bisou bisous | beso besos | bacio baci | beijo beijos
🤗 🫂 | | hug hugs | umarmung umarme | câlin câlins | abrazo abrazos | abbraccio abbracci | abraço abraços
😠 😡 | | angry mad furious | wütend sauer böse | fâché fâchée colère énervé | enfadado enfadada enojado enojada furioso | arrabbiato arrabbiata furioso | zangado zangada raiva
😴 🥱 | zzz | tired sleepy sleep | müde schlafen | fatigué fatiguée dormir | cansado cansada sueño dormir | stanco stanca sonno dormire | cansado cansada sono dormir
😎 | | cool | cool | cool | genial guay | figo fico | legal
😔 🙏 | | sorry | sorry entschuldigung | désolé désolée pardon | perdón disculpa | scusa scusami | desculpa desculpe
🙏 😊 | | thanks thank thx | danke dankeschön | merci | gracias | grazie | obrigado obrigada
🙏 | | please pray | bitte | prière | rezar | prego pregare | rezar
👍 👌 | +1 ok | okay yes yep | okay | oui ouais | vale | | beleza
👎 🙅 | -1 | nope | nö | | | |
👋 | | hi hello hey bye goodbye | hallo hi tschüss | salut bonjour coucou | hola adiós | ciao salve | oi olá tchau
👏 | | bravo applause clap | bravo applaus | bravo applaudir | bravo aplauso | bravo brava applausi | parabéns aplausos
🎉 🥳 | | congrats congratulations party celebrate | glückwunsch party feier feiern | félicitations bravo fête | felicidades enhorabuena fiesta | congratulazioni auguri festa | festa
🎂 🎉 🎈 | | birthday bday | geburtstag | anniversaire | cumpleaños cumple | compleanno | aniversário niver
💪 | | strong strength gym workout | stark kraft training | fort force muscu | fuerte fuerza gimnasio | forte forza palestra | forte força academia
🔥 | | fire lit | feuer | feu | fuego | fuoco | fogo
💯 | 100 | perfect | perfekt | parfait parfaite | perfecto perfecta | perfetto perfetta | perfeito perfeita
🤞 🍀 | | luck | glück daumen | chance | suerte | fortuna | sorte
🤔 | | hmm thinking | hm hmm | hmm | hmm | hmm | hmm
🤷 | | idk dunno whatever | keineahnung egal | jsp | nosé | boh | seilá
🤦 | | facepalm | | | | |
🙄 | | eyeroll | augenrollen | | | |
😱 😨 | | omg scared fear shocked | angst schock | peur choqué | miedo susto | paura spavento | medo susto
😅 | | phew oops | puh ups | oups ouf | uf ups | uff ops | ufa ops
😳 | | embarrassed awkward | peinlich | gêné gênant | vergüenza | imbarazzo | vergonha
🤢 🤮 | | sick gross yuck | übel eklig | beurk nausée | asco náuseas | schifo nausea | nojo enjoo
🤒 😷 | | ill fever flu | krank fieber grippe | malade fièvre grippe | enfermo enferma fiebre gripe | malato malata febbre influenza | doente febre gripe
🥵 ☀️ | | hot | heiß | chaud | calor | caldo | calor
🥶 ❄️ | | cold freezing | kalt | froid | frío | freddo | frio
🤯 | | mindblown | | | | |
🤫 | | shh secret | psst geheim geheimnis | chut secret | secreto | segreto | segredo
😈 | | naughty evil | teuflisch | diable | diablo travieso | diavolo | diabo
💔 | | heartbroken heartbreak | herzschmerz liebeskummer | | desamor | |
☀️ 😎 | | sun sunny | sonne sonnig | soleil ensoleillé | sol soleado | sole soleggiato | sol ensolarado
🌧️ ☔ | | rain rainy | regen | pluie | lluvia | pioggia | chuva
❄️ ☃️ | | snow | schnee | neige | nieve | neve | neve
🌙 😴 | | night goodnight | nacht | nuit | noche | notte | noite
🌅 ☀️ | | morning | | matin | | mattina buongiorno | manhã
🏖️ ☀️ | | beach holiday vacation | strand urlaub | plage vacances | playa vacaciones | spiaggia vacanza vacanze | praia férias
☕ | | coffee | kaffee | café | café | caffè | café
🍵 🫖 | | tea | tee | thé | té | tè | chá
🍺 🍻 | | beer | bier | bière | cerveza | birra | cerveja
🥂 🍻 | | cheers | prost | santé | salud | salute | saúde
🍷 | | wine | wein | vin | vino | vino | vinho
😋 🍽️ | | yummy delicious hungry | lecker hunger | miam délicieux faim | delicioso hambre | delizioso fame | delícia delicioso fome
🍽️ | | dinner lunch | abendessen mittagessen | dîner déjeuner | cena almuerzo | cena pranzo | jantar almoço
🥐 ☕ | | breakfast | frühstück | | desayuno | colazione |
🚗 🚙 | | car | auto | voiture | coche carro | macchina auto | carro
✈️ | | plane flight airplane travel trip | flugzeug flug reise | avion vol voyage | avión vuelo viaje | aereo volo viaggio | avião voo viagem
🚲 | | bike bicycle | fahrrad rad | vélo | bici bicicleta | bici bicicletta | bici bicicleta
🏠 🏡 | | home house | haus zuhause | maison | casa | casa | casa
💼 💻 | | work job | arbeit | travail boulot | trabajo | lavoro | trabalho
🏫 📚 | | school | schule | école | escuela colegio | scuola | escola
📚 📖 | | book books reading study | buch bücher lesen lernen | livre livres lire | libro libros leer estudiar | libro libri leggere studiare | livro livros ler estudar
💰 🤑 | | money | geld | argent | dinero | soldi | dinheiro
📞 📱 | | phone | anruf telefon handy | appel téléphone | llamada teléfono móvil | chiamata telefono cellulare | ligação telefone celular
🎵 🎶 | | music song | musik lied | musique chanson | música canción | musica canzone | música canção
💃 🕺 | | dance dancing | tanzen tanz | danser danse | bailar baile | ballare ballo | dançar dança
⚽ | | football soccer | fußball | foot football | fútbol | calcio | futebol
🏃 | | running jogging | joggen | courir | correr | correre corsa | correr corrida
🎁 | | gift present | geschenk | cadeau | regalo | regalo | presente
🎄 🎅 | | christmas xmas | weihnachten | noël | navidad | natale | natal
🎃 👻 | | halloween | halloween | halloween | halloween | halloween | halloween
🐶 🐕 | | dog doggy | hund | chien | perro | cane | cachorro cão
🐱 🐈 | | cat kitty | katze | chat | gato | gatto | gato
👶 | | baby | baby | bébé | bebé | bimbo neonato | bebê
🚀 | | rocket launch | rakete | fusée | cohete | razzo | foguete
✅ ✔️ | | done | erledigt fertig | fini | listo | | pronto
⏰ ⏳ | | hurry deadline | eilig | retard | prisa | ritardo | atrasado
💩 | | poop shit crap | kacke scheiße | caca merde | caca mierda | cacca merda | cocô merda
"""

LANGUAGES = ["any", "en", "de", "fr", "es", "it", "pt"]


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
