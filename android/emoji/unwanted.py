"""Words in the names of emoji that people nearly always type for something else, written for Clippond.

"New" is in "new moon", but nobody who types it wants a moon.
"""

LISTS = {
    "en": """
        aerial american americas anatomical anger articulated artist arts auto away balance bar beating behind billed
        biting black blood blue board bolt bouncing bow bowing bowl box broken brown bubble building bust cabinet canned
        cap ceremony chains chart child classical clinking closed club collision confounded control convenience cooked
        course cracker credit crossed cup curl cut dashing deciduous decoration decreasing delivery department derelict
        desktop die disc dish disk dividers diving dizzy dotted down dress drop drum eight eight-thirty electric eleven
        eleven-thirty empty engine exclamation expressionless facing fallen field file finger first five five-thirty flash
        flat floppy flushed folded folder folding foot forward four four-thirty framed frames french full game getting
        glass globe glowing goal ground growing guard guide hands handle head high hole hook horizontal identification
        inbox incoming increasing index japanese jack kick knot lab label lady last leafless leafy left leftwards leg
        letter level lifting light line link linked lip liquid locked long loudly low lying machine manual mark martial
        mechanical medium melting men middle military milky mobile mount mouth mrs muted nail national nesting net neutral
        new nine nine-thirty not note nut office officer oil old one one-thirty open optical outbox over page palm palms
        paper partying passenger performing petri pick picture piece pile pin pinched place playing pleading pod pointing
        pole polish post potted pound pouring pump quarter racing rail raised raising receiver reminder revolving right
        rightwards ringed roasted roll rolled root round rowing safety score seat seven seven-thirty shaking shaved shell
        shooting showing sign silhouette single six six-thirty slash slightly slot small soft sparkling speaking speech
        speed spiral sport sports spouting squinting standing stars steaming stone store straight studio stuffed suit
        suspension sweet symbol tabs taking ten ten-thirty test three three-thirty thumbs tipping together top tower track
        traffic tray triangular tropical tube twelve twelve-thirty two two-thirty uniform unlocked utility vegetable
        vehicle vertical viewing voltage volume wand waning watch wave waxing way wearing web weights white wing women
        working world worn wrapped yellow you feeding people medical spade control gem horn mask pot plant card star-struck
        pin rock ring root rose square key saw scale seal ship shoe pen meat motor point pushing sheaf squid stop water
        """,
    "de": """
        abnehmend antik aufgestellt auge ball bahn baum bild blasen blau blind bogen braun brief damen dampf doppelgesicht
        einsam erhoben feder fest finger gebrochen gekreuzt gelb geschlossen geste grau groß grün hoch herren japan
        japanisch junge jung klein kopf leicht lila man mann männer frauen mund märchen note offen ohne orange ordner
        organ pickel post protest rettung ring schlagen schneiden schwarz sicherheit sitz sprechen stern stehen tor
        verdrehen verfallen verlegen verwegen wachsen wache waage wasser weiß welt wenig wirbel zug zunehmend zuwerfen
        zusammenstoß zwei älter spiel säule schloss kreisen kreuz kampf militär papier pik pfund bank berge kinder kind
        spross stopp stern umgekehrt abflug haken heulen hände irre karo könig käfer lama leiter loch nagel nadel pink
        """,
    "fr": """
        adulte aile arc arrêt balance bancaire barre basse baisse blanc blasé blouse botte bouche boutons bulle bureaux
        buste bâtiment carte carreau casque contracté corbeille couple course croisées croisés cuisse croissant debout
        dent dés disque doigt droite décamper désert enfant femme feuille fil fille flash flèche gauche garçon garde goutte
        guide hausse heure homme image japonais jeu journal lampe langue main mains marche mer mexicain midi militaire
        minuit monde monstre mort mère mécontent neutre niveau noir note officier orange ouvert page père pied pierre pièce
        plat poids point poste pot racine rose rouge règle semi signets siège spectacle temps tension tour tête type vague
        verre vert verte verser violet vis ville voix yeux âgé âgée échec étoile œil barre épi travaux bois bouton pile
        """,
    "es": """
        abajo abierta abiertas abierto abrigo aérea aguja ala alza antigua arriba arco azul bala banco bandeja barras
        blanca blanco boca bola bolsa borrar brillante cabeza campaña carreras carta cerrado cine clásico construcción
        control copa corona correo creciente cristal crédito cruzadas cuarto cuaderno dado decoración dedos desierta diana
        diente disco diálogo eléctrico enfado entrada espiral estación estudio exclamación flash fuente golpe gota
        gris gráfico guardia guía hoja hojas hombre hoyo infante izquierda lazo llama llena llave madera mano manos mar
        mayor menguante mercado mesa montaña monte morado mujer máquina nacional naranja negro neutral niña niño nota
        obras ojo ojos orden oro pala palo palos parada pareja parque pasajeros patrimonio pensamiento persona pie piedra
        pierna pies pieza pila planta plata poste preciosa próximo puntos punto pulgar página radio raíz red regla reparto
        revés rojo rosa roto rubia rueda salida saludo seguridad señal silencio sobre sobremesa suspensión tableta tarro
        tarjeta tienda torre unidos urna vaina vaso vehículo verde volumen voltaje vía cara muñecas pico picas picante
        """,
    "it": """
        aerea africa agente ago ala alta alzata america americano anelli aperta aperte aperto arancione arco argento
        ascendente asia asporto australia azzurro balena banca barre bianco blu bocca bronzo buca buco calante carta cartella
        case chiave chiuso cibo cinema coppa coppia corno corona corrucciata credito crescente cristallo cuori destra disco
        dito dita divisori dolce edile elettrica europa fermata fetta fisso file filo foglia gamba gesto giallo giapponese
        giapponesi gibbosa grafico grigio guardia imbronciata impronta indice inglese ingresso inviata isola lampeggiante
        libertà lingua mani mano marrone memo militare monte montagne motore naso nastro nero nodo nota note nuova occhi
        occhio operaio orizzontale oro osso otto pagina palla parco pesca pezzo pianta piatto piede piedi piena pollice posta
        postale profilo punti quadri quadro quattro rosa rossa rosso rotelle ruota russe sale saluto segnale sfera sinistra
        slot spade spesa spina squadra stazione stella suv taglio tensione testa torre tropicale undici ufficio unita verde
        verticale vetro vento viola volo volume via vittoria collegamento scala persona cadente rabbia pellicola
        """,
    "pt": """
        abertas aberto agulha alta alvo amarelo antiga anéis aperto arco asa assada assento atadura azul bala banco bandeja
        banheira base boca boia bolsa branco brilhante busto cabeça caderno caidiça caixa caixão campo cartão cereja chave
        chegando cheia cima cinema colisão comida compras comprido construção controle convexa conveniência copas copo
        corrente crescendo crescente cristal crédito cruzadas cruzados côncava dado decorativo dedo dedos departamentos
        desapontado direito disco diálogo dois elétrica emoldurado enrolado ensaio entrada escada esquerdo espiral estação
        estrela estúdio exclamação feminina feminino fechado fita flash folha folhas fonte formatura gigante girando gota
        grego guarda gráfico guia horizontal ingresso inglesa laranja levantada liberdade link loja líquido mamãe mão mãos
        marcador marrom mesa militar minguante montanha mulher neutro noel nova olho olhos ouro ouvido página papai papel
        pare parque pasta partido pedra pena pensamento pequena pequeno pesca peso petri placa planta polegar pontos ponto
        posto postal pouca prata prato preto proteção quarto rapidez redonda roda rodas rosa roxo russa saco saída seca seta
        sinal soco surda tacha tensão tomada torre triangular van vaso vento verde vermelha vertical voando voador volume
        água óleo índice homem pessoa pescoço peru oração cão
        """,
    "hi_Latn": """
        bride carpenter clock cloud frown golf horns ice kataar man mountain mute oncoming person pinata shrug walk woman
        """,
}


def words(language):
    return set(LISTS.get(language, "").split())
