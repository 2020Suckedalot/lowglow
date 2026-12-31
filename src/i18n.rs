//! Interface languages. English text is the key; anything missing falls back to it.
pub const LANGS: [&str; 6] = ["English", "Español", "Français", "Deutsch", "Português", "Русский"];

pub fn detect() -> usize {
    let l = sys_locale::get_locale().unwrap_or_default().to_lowercase();
    ["en", "es", "fr", "de", "pt", "ru"].iter().position(|c| l.starts_with(c)).unwrap_or(0)
}

pub fn tr(lang: usize, en: &'static str) -> &'static str {
    if lang == 0 {
        return en;
    }
    TABLE.iter().find(|r| r[0] == en).map_or(en, |r| r[lang])
}

#[rustfmt::skip]
const TABLE: [[&str; 6]; 102] = [
    ["Search", "Buscar", "Rechercher", "Suchen", "Buscar", "Поиск"],
    ["Liked Songs", "Canciones que te gustan", "Titres likés", "Lieblingssongs", "Músicas curtidas", "Любимые треки"],
    ["Local files", "Archivos locales", "Fichiers locaux", "Lokale Dateien", "Arquivos locais", "Локальные файлы"],
    ["Your year", "Tu año", "Votre année", "Dein Jahr", "Seu ano", "Ваш год"],
    ["Settings", "Ajustes", "Réglages", "Einstellungen", "Configurações", "Настройки"],
    ["Playlists", "Listas", "Playlists", "Playlists", "Playlists", "Плейлисты"],
    ["Loading…", "Cargando…", "Chargement…", "Lädt…", "Carregando…", "Загрузка…"],
    ["songs", "canciones", "titres", "Songs", "músicas", "треков"],
    ["Sign in with Spotify", "Entrar con Spotify", "Se connecter à Spotify", "Mit Spotify anmelden", "Entrar com o Spotify", "Войти через Spotify"],
    ["Play local files", "Reproducir archivos locales", "Lire des fichiers locaux", "Lokale Dateien abspielen", "Tocar arquivos locais", "Играть локальные файлы"],
    ["Waiting for your browser…", "Esperando al navegador…", "En attente du navigateur…", "Warte auf den Browser…", "Aguardando o navegador…", "Ожидание браузера…"],
    ["Connecting…", "Conectando…", "Connexion…", "Verbinde…", "Conectando…", "Подключение…"],
    ["Cancel", "Cancelar", "Annuler", "Abbrechen", "Cancelar", "Отмена"],
    ["Needs Spotify Premium", "Requiere Spotify Premium", "Nécessite Spotify Premium", "Benötigt Spotify Premium", "Requer Spotify Premium", "Нужен Spotify Premium"],
    ["Your Spotify, on a diet", "Tu Spotify, a dieta", "Votre Spotify, au régime", "Dein Spotify auf Diät", "Seu Spotify, de dieta", "Ваш Spotify на диете"],
    ["Nothing playing yet", "Aún no suena nada", "Aucune lecture en cours", "Noch keine Wiedergabe", "Nada tocando ainda", "Пока ничего не играет"],
    ["No synced lyrics for this song", "Sin letra sincronizada", "Pas de paroles synchronisées", "Kein synchroner Songtext", "Sem letra sincronizada", "Нет синхронного текста"],
    ["Search for a song or artist, or paste a link", "Busca una canción o artista, o pega un enlace", "Cherchez un titre ou un artiste, ou collez un lien", "Song oder Künstler suchen oder Link einfügen", "Busque uma música ou artista, ou cole um link", "Найдите трек или артиста, или вставьте ссылку"],
    ["Close", "Cerrar", "Fermer", "Schließen", "Fechar", "Закрыть"],
    ["Equalizer", "Ecualizador", "Égaliseur", "Equalizer", "Equalizador", "Эквалайзер"],
    ["Flat", "Plano", "Neutre", "Neutral", "Plano", "Ровно"],
    ["Bass", "Graves", "Basses", "Bass", "Graves", "Басы"],
    ["Vocals", "Voces", "Voix", "Stimme", "Vocais", "Вокал"],
    ["Treble", "Agudos", "Aigus", "Höhen", "Agudos", "Высокие"],
    ["Loudness", "Sonoridad", "Loudness", "Loudness", "Loudness", "Громкость"],
    ["Night", "Noche", "Nuit", "Nacht", "Noite", "Ночь"],
    ["Effects", "Efectos", "Effets", "Effekte", "Efeitos", "Эффекты"],
    ["Stereo width", "Amplitud estéreo", "Largeur stéréo", "Stereobreite", "Largura estéreo", "Ширина стерео"],
    ["Room", "Sala", "Salle", "Raum", "Sala", "Зал"],
    ["Sleep timer", "Temporizador", "Minuterie", "Sleeptimer", "Timer de sono", "Таймер сна"],
    ["Off", "No", "Non", "Aus", "Não", "Выкл"],
    ["On", "Sí", "Oui", "An", "Sim", "Вкл"],
    ["End of song", "Fin de canción", "Fin du titre", "Songende", "Fim da música", "Конец трека"],
    ["min", "min", "min", "Min.", "min", "мин"],
    ["Discord status", "Estado de Discord", "Statut Discord", "Discord-Status", "Status do Discord", "Статус Discord"],
    ["Paste your Discord application ID", "Pega el ID de tu aplicación de Discord", "Collez l’ID de votre application Discord", "Discord-Anwendungs-ID einfügen", "Cole o ID do seu aplicativo do Discord", "Вставьте ID приложения Discord"],
    ["Language", "Idioma", "Langue", "Sprache", "Idioma", "Язык"],
    ["minutes listened", "minutos escuchados", "minutes d’écoute", "Minuten gehört", "minutos ouvidos", "минут музыки"],
    ["different songs", "canciones distintas", "titres différents", "verschiedene Songs", "músicas diferentes", "разных треков"],
    ["artists", "artistas", "artistes", "Künstler", "artistas", "артистов"],
    ["Top artists", "Artistas principales", "Top artistes", "Top-Künstler", "Top artistas", "Лучшие артисты"],
    ["Top songs", "Canciones principales", "Top titres", "Top-Songs", "Top músicas", "Лучшие треки"],
    ["Your recap grows as you listen in Lowglow.", "Tu resumen crece al escuchar en Lowglow.", "Votre bilan se remplit en écoutant avec Lowglow.", "Dein Rückblick wächst, wenn du mit Lowglow hörst.", "Seu resumo cresce conforme você ouve no Lowglow.", "Итоги пополняются, пока вы слушаете в Lowglow."],
    ["Drop music files or a folder onto this window to play them.", "Suelta música o una carpeta en esta ventana.", "Déposez de la musique ou un dossier sur cette fenêtre.", "Zieh Musik oder einen Ordner auf dieses Fenster.", "Solte músicas ou uma pasta nesta janela.", "Перетащите музыку или папку в это окно."],
    ["Home", "Inicio", "Accueil", "Start", "Início", "Главная"],
    ["Good morning", "Buenos días", "Bonjour", "Guten Morgen", "Bom dia", "Доброе утро"],
    ["Good afternoon", "Buenas tardes", "Bon après-midi", "Guten Tag", "Boa tarde", "Добрый день"],
    ["Good evening", "Buenas noches", "Bonsoir", "Guten Abend", "Boa noite", "Добрый вечер"],
    ["Recently played", "Escuchado hace poco", "Écoutés récemment", "Zuletzt gehört", "Tocadas recentemente", "Недавно играло"],
    ["From your Liked Songs", "De tus canciones favoritas", "De vos titres likés", "Aus deinen Lieblingssongs", "Das suas músicas curtidas", "Из любимых треков"],
    ["Mixes for you", "Mezclas para ti", "Mix pour vous", "Mixe für dich", "Mixes para você", "Миксы для вас"],
    ["Songs like this one", "Canciones parecidas", "Titres similaires", "Ähnliche Songs", "Músicas parecidas", "Похожие треки"],
    ["Player", "Reproductor", "Lecteur", "Player", "Player", "Плеер"],
    ["Built-in", "Integrado", "Intégré", "Eingebaut", "Integrado", "Встроенный"],
    ["Spotify's own player", "Reproductor de Spotify", "Lecteur de Spotify", "Spotifys eigener Player", "Player do Spotify", "Плеер Spotify"],
    ["Set up Spotify's player", "Configurar el reproductor de Spotify", "Configurer le lecteur de Spotify", "Spotifys Player einrichten", "Configurar o player do Spotify", "Настроить плеер Spotify"],
    ["Spotify does not let every account play through other apps' built-in players. If songs stay silent, use Spotify's official player, Soloist, instead. Lowglow stays your remote, library and visuals.", "Spotify no permite a todas las cuentas reproducir con el reproductor integrado de otras apps. Si no se oye nada, usa Soloist, el reproductor oficial de Spotify. Lowglow sigue siendo tu mando, biblioteca y visuales.", "Spotify ne permet pas à tous les comptes d’écouter via le lecteur intégré d’autres applis. Si rien ne s’entend, utilisez Soloist, le lecteur officiel de Spotify. Lowglow reste votre télécommande, bibliothèque et visuels.", "Spotify lässt nicht jedes Konto über eingebaute Player anderer Apps abspielen. Bleibt es still, nutze Soloist, Spotifys offiziellen Player. Lowglow bleibt Fernbedienung, Bibliothek und Visuals.", "O Spotify não permite que todas as contas toquem pelo player integrado de outros apps. Se ficar sem som, use o Soloist, o player oficial do Spotify. O Lowglow continua sendo seu controle, biblioteca e visuais.", "Spotify не всем аккаунтам разрешает играть через встроенные плееры других приложений. Если звука нет, используйте Soloist, официальный плеер Spotify. Lowglow останется пультом, медиатекой и визуализацией."],
    ["Get the player", "Descarga el reproductor", "Obtenir le lecteur", "Player holen", "Baixe o player", "Скачайте плеер"],
    ["A small download straight from Spotify. By downloading it you accept Spotify's terms for it.", "Una pequeña descarga directa de Spotify. Al descargarlo aceptas sus condiciones.", "Un petit téléchargement direct depuis Spotify. En le téléchargeant, vous acceptez ses conditions.", "Ein kleiner Download direkt von Spotify. Damit akzeptierst du Spotifys Bedingungen dafür.", "Um pequeno download direto do Spotify. Ao baixar, você aceita os termos dele.", "Небольшая загрузка прямо со Spotify. Скачивая, вы принимаете его условия."],
    ["Add your key", "Añade tu clave", "Ajoutez votre clé", "Schlüssel hinzufügen", "Adicione sua chave", "Добавьте ключ"],
    ["Open Spotify's page, sign in, make a Soloist key and copy it. Then come back and paste it here. It needs Premium and stays on this computer.", "Abre la página de Spotify, inicia sesión, crea una clave de Soloist y cópiala. Luego pégala aquí. Requiere Premium y se queda en este ordenador.", "Ouvrez la page de Spotify, connectez-vous, créez une clé Soloist et copiez-la. Puis collez-la ici. Premium requis ; elle reste sur cet ordinateur.", "Öffne Spotifys Seite, melde dich an, erstelle einen Soloist-Schlüssel und kopiere ihn. Füge ihn dann hier ein. Er braucht Premium und bleibt auf diesem Computer.", "Abra a página do Spotify, entre, crie uma chave do Soloist e copie. Depois cole aqui. Requer Premium e fica neste computador.", "Откройте страницу Spotify, войдите, создайте ключ Soloist и скопируйте его. Затем вставьте здесь. Нужен Premium; ключ остаётся на этом компьютере."],
    ["Pick Lowglow once", "Elige Lowglow una vez", "Choisissez Lowglow une fois", "Lowglow einmal auswählen", "Escolha o Lowglow uma vez", "Один раз выберите Lowglow"],
    ["Open the Spotify app on your phone or computer, on the same Wi-Fi. Play anything, tap the devices icon and choose Lowglow. If Windows asks about network access, allow it.", "Abre la app de Spotify en tu móvil u ordenador, en la misma Wi-Fi. Reproduce algo, toca el icono de dispositivos y elige Lowglow. Si Windows pide acceso a la red, permítelo.", "Ouvrez l’appli Spotify sur votre téléphone ou ordinateur, sur le même Wi-Fi. Lancez un titre, touchez l’icône des appareils et choisissez Lowglow. Si Windows demande l’accès réseau, autorisez-le.", "Öffne die Spotify-App auf Handy oder Computer im selben WLAN. Spiel etwas ab, tippe auf das Gerätesymbol und wähle Lowglow. Fragt Windows nach Netzwerkzugriff, erlaube ihn.", "Abra o app do Spotify no celular ou computador, no mesmo Wi-Fi. Toque algo, abra o ícone de dispositivos e escolha Lowglow. Se o Windows pedir acesso à rede, permita.", "Откройте Spotify на телефоне или компьютере в той же сети Wi-Fi. Включите что-нибудь, нажмите значок устройств и выберите Lowglow. Если Windows спросит о доступе к сети, разрешите."],
    ["Download from Spotify", "Descargar de Spotify", "Télécharger depuis Spotify", "Von Spotify laden", "Baixar do Spotify", "Скачать со Spotify"],
    ["Open Spotify's page", "Abrir la página de Spotify", "Ouvrir la page de Spotify", "Spotifys Seite öffnen", "Abrir a página do Spotify", "Открыть страницу Spotify"],
    ["Paste key", "Pegar clave", "Coller la clé", "Schlüssel einfügen", "Colar chave", "Вставить ключ"],
    ["Waiting for you to pick Lowglow…", "Esperando a que elijas Lowglow…", "En attente de votre choix…", "Warte auf deine Auswahl…", "Esperando você escolher o Lowglow…", "Ждём, пока вы выберете Lowglow…"],
    ["Starting…", "Iniciando…", "Démarrage…", "Startet…", "Iniciando…", "Запуск…"],
    ["Start listening", "Empezar a escuchar", "Commencer l’écoute", "Loshören", "Começar a ouvir", "Начать слушать"],
    ["Try again", "Reintentar", "Réessayer", "Erneut versuchen", "Tentar de novo", "Повторить"],
    ["Use the built-in player", "Usar el reproductor integrado", "Utiliser le lecteur intégré", "Eingebauten Player nutzen", "Usar o player integrado", "Встроенный плеер"],
    ["The equalizer, effects and crossfade work with the built-in player only.", "El ecualizador, los efectos y el fundido solo funcionan con el reproductor integrado.", "L’égaliseur, les effets et le fondu ne marchent qu’avec le lecteur intégré.", "Equalizer, Effekte und Überblendung gehen nur mit dem eingebauten Player.", "O equalizador, os efeitos e o crossfade só funcionam com o player integrado.", "Эквалайзер, эффекты и кроссфейд работают только со встроенным плеером."],
    ["Open log folder", "Abrir carpeta del registro", "Ouvrir le dossier du journal", "Protokollordner öffnen", "Abrir pasta do log", "Открыть папку журнала"],
    ["Update now", "Actualizar", "Mettre à jour", "Aktualisieren", "Atualizar", "Обновить"],
    ["Updating…", "Actualizando…", "Mise à jour…", "Aktualisiert…", "Atualizando…", "Обновление…"],
    ["Add to desktop", "Añadir al escritorio", "Ajouter au bureau", "Auf den Desktop", "Pôr na área de trabalho", "На рабочий стол"],
    ["Shuffle", "Aleatorio", "Lecture aléatoire", "Zufallswiedergabe", "Aleatório", "Перемешать"],
    ["Previous", "Anterior", "Précédent", "Zurück", "Anterior", "Предыдущий"],
    ["Next", "Siguiente", "Suivant", "Weiter", "Próxima", "Следующий"],
    ["Repeat", "Repetir", "Répéter", "Wiederholen", "Repetir", "Повтор"],
    ["Repeating this song", "Repitiendo esta canción", "Ce titre en boucle", "Dieser Song wird wiederholt", "Repetindo esta música", "Повтор этого трека"],
    ["Play", "Reproducir", "Lecture", "Abspielen", "Tocar", "Играть"],
    ["Pause", "Pausa", "Pause", "Pause", "Pausar", "Пауза"],
    ["Volume", "Volumen", "Volume", "Lautstärke", "Volume", "Громкость"],
    ["Mute", "Silenciar", "Couper le son", "Stumm", "Silenciar", "Без звука"],
    ["Unmute", "Activar sonido", "Rétablir le son", "Ton an", "Ativar som", "Включить звук"],
    ["Lyrics", "Letra", "Paroles", "Songtext", "Letra", "Текст песни"],
    ["Full screen", "Pantalla completa", "Plein écran", "Vollbild", "Tela cheia", "Во весь экран"],
    ["Leave full screen", "Salir de pantalla completa", "Quitter le plein écran", "Vollbild beenden", "Sair da tela cheia", "Выйти из полного экрана"],
    ["Mini player", "Minirreproductor", "Mini-lecteur", "Miniplayer", "Miniplayer", "Мини-плеер"],
    ["Leave mini player", "Salir del minirreproductor", "Quitter le mini-lecteur", "Miniplayer beenden", "Sair do miniplayer", "Закрыть мини-плеер"],
    ["Back to library", "Volver a la biblioteca", "Retour à la bibliothèque", "Zur Bibliothek", "Voltar à biblioteca", "К медиатеке"],
    ["Next scene", "Siguiente escena", "Scène suivante", "Nächste Szene", "Próxima cena", "Следующая сцена"],
    ["Crossfade", "Fundido", "Fondu enchaîné", "Überblendung", "Crossfade", "Кроссфейд"],
    ["Open player", "Abrir reproductor", "Ouvrir le lecteur", "Player öffnen", "Abrir player", "Открыть плеер"],
    ["Visualizer", "Visualizador", "Visualiseur", "Visualizer", "Visualizador", "Визуализатор"],
    ["click to change", "clic para cambiar", "cliquer pour changer", "Klick zum Wechseln", "clique para mudar", "нажмите, чтобы сменить"],
    ["Bars", "Barras", "Barres", "Balken", "Barras", "Столбики"],
    ["Wave", "Onda", "Vague", "Welle", "Onda", "Волна"],
    ["Capsules", "Cápsulas", "Capsules", "Kapseln", "Cápsulas", "Капсулы"],
    ["Dots", "Puntos", "Points", "Punkte", "Pontos", "Точки"],
    ["Glow", "Brillo", "Lueur", "Leuchten", "Brilho", "Сияние"],
];

#[cfg(test)]
#[test]
fn every_string_is_translated_and_drawable() {
    use ab_glyph::Font;
    let f = ab_glyph::FontRef::try_from_slice(include_bytes!("../assets/text.ttf")).unwrap();
    for s in TABLE.iter().flatten().chain(&LANGS) {
        assert!(!s.is_empty());
        assert!(s.chars().all(|c| f.glyph_id(c).0 != 0), "{s}");
    }
    assert_eq!(tr(3, "Settings"), "Einstellungen");
}
