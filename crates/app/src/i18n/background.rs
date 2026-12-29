use super::texts;

texts! {
    OPEN = "Open TurboCord" | "Ouvrir TurboCord";
    SILENCE = "Mute notifications" | "Couper les notifications";
    CHECK_UPDATES = "Check for updates" | "Chercher des mises à jour";
    QUIT = "Quit TurboCord" | "Quitter TurboCord";
    NEW_ACTIVITY = "Unread messages" | "Messages non lus";

    REPLY = "Reply" | "Répondre";
    NOT_SENT = "Your answer was not sent" | "Votre réponse n’a pas été envoyée";
    MARK_READ = "Mark as read" | "Marquer comme lu";

    STILL_TITLE = "TurboCord is still connected" | "TurboCord reste connecté";
    STILL_TRAY = "Its icon is next to the clock. Settings › Window and start-up changes what closing the window does." | "Son icône est près de l’horloge. Paramètres › Fenêtre et démarrage change ce que fait la fermeture de la fenêtre.";
    KEEP_TITLE = "Keep TurboCord connected?" | "Garder TurboCord connecté ?";
    KEEP_TEXT = "It can go on receiving messages without its window. This desktop shows no icon for such applications: start TurboCord again to find its window. Ctrl+Q quits for good." | "Il peut continuer à recevoir les messages sans sa fenêtre. Ce bureau n’affiche pas d’icône pour ces applications : relancez TurboCord pour retrouver sa fenêtre. Ctrl+Q le quitte pour de bon.";
    KEEP_CALL = "Your call goes on too, with your microphone." | "Votre appel continue aussi, avec votre micro.";
    CALL_GOES_ON = "Your call goes on" | "Votre appel continue";
    CALL_OVER = "Your call is over" | "Votre appel est terminé";
    VIDEO_OVER = "You are not showing this any more" | "Vous ne montrez plus ceci";
    STILL_SHARING = "The others still see your screen." | "Les autres voient toujours votre écran.";
    STILL_FILMED = "The others still see your camera." | "Les autres voient toujours votre caméra.";
    STILL_BOTH = "The others still see your screen and your camera." | "Les autres voient toujours votre écran et votre caméra.";
    still_there(channel) = "You are still in {channel}, and your microphone is on. Open TurboCord to leave." | "Vous êtes toujours dans {channel}, et votre micro est ouvert. Ouvrez TurboCord pour quitter l’appel.";
    still_there_muted(channel) = "You are still in {channel}. Your microphone is off." | "Vous êtes toujours dans {channel}. Votre micro est coupé.";
    still_with(name) = "You are still in the call with {name}, and your microphone is on. Open TurboCord to leave." | "Vous êtes toujours dans l’appel avec {name}, et votre micro est ouvert. Ouvrez TurboCord pour le quitter.";
    still_with_muted(name) = "You are still in the call with {name}. Your microphone is off." | "Vous êtes toujours dans l’appel avec {name}. Votre micro est coupé.";
    KEEP = "Keep connected" | "Garder connecté";
    STOP = "Quit" | "Quitter";

    PAGE = "Window and start-up" | "Fenêtre et démarrage";
    WINDOW_GROUP = "Window" | "Fenêtre";
    RUN = "Stay connected when the window is closed" | "Rester connecté quand la fenêtre est fermée";
    RUN_DETAIL = "The window gives its memory back, messages keep arriving." | "La fenêtre rend sa mémoire, les messages continuent d’arriver.";
    QUIT_DETAIL = "Goes offline and stops, whatever closing the window does (Ctrl+Q)." | "Se déconnecte et s’arrête, quoi que fasse la fermeture de la fenêtre (Ctrl+Q).";
    AUTOSTART = "Start with the session" | "Démarrer avec la session";
    HIDDEN = "Without showing the window" | "Sans montrer la fenêtre";
    HIDDEN_DETAIL = "When TurboCord starts with the session." | "Quand TurboCord démarre avec la session.";
    AUTOSTART_FAILED = "This could not be changed on this system." | "Ce réglage n’a pas pu être changé sur ce système.";
    TRY = "Send a test notification" | "Envoyer une notification d’essai";
    TRY_TEXT = "Notifications work." | "Les notifications fonctionnent.";
}
