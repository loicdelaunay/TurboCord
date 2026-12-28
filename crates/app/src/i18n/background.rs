use super::texts;

texts! {
    OPEN = "Open TurboCord" | "Ouvrir TurboCord";
    SILENCE = "Mute notifications" | "Couper les notifications";
    CHECK_UPDATES = "Check for updates" | "Chercher des mises à jour";
    QUIT = "Quit TurboCord" | "Quitter TurboCord";
    NEW_ACTIVITY = "Unread messages" | "Messages non lus";

    REPLY = "Reply" | "Répondre";
    REPLY_HINT = "Write a reply" | "Écrire une réponse";
    MARK_READ = "Mark as read" | "Marquer comme lu";

    STILL_TITLE = "TurboCord is still connected" | "TurboCord reste connecté";
    STILL_TRAY = "Its icon is next to the clock. Settings › Notifications changes what closing the window does." | "Son icône est près de l’horloge. Paramètres › Notifications change ce que fait la fermeture de la fenêtre.";
    KEEP_TITLE = "Keep TurboCord connected?" | "Garder TurboCord connecté ?";
    KEEP_TEXT = "It can go on receiving messages without its window. This desktop shows no icon for such applications: start TurboCord again to find its window. Ctrl+Q quits for good." | "Il peut continuer à recevoir les messages sans sa fenêtre. Ce bureau n’affiche pas d’icône pour ces applications : relancez TurboCord pour retrouver sa fenêtre. Ctrl+Q le quitte pour de bon.";
    KEEP = "Keep connected" | "Garder connecté";
    STOP = "Quit" | "Quitter";

    PAGE = "Notifications" | "Notifications";
    WINDOW_GROUP = "Window" | "Fenêtre";
    RUN = "Stay connected when the window is closed" | "Rester connecté quand la fenêtre est fermée";
    RUN_DETAIL = "The window gives its memory back, messages keep arriving." | "La fenêtre rend sa mémoire, les messages continuent d’arriver.";
    QUIT_DETAIL = "Goes offline and stops, whatever closing the window does (Ctrl+Q)." | "Se déconnecte et s’arrête, quoi que fasse la fermeture de la fenêtre (Ctrl+Q).";
    AUTOSTART = "Start with the session" | "Démarrer avec la session";
    HIDDEN = "Without showing the window" | "Sans montrer la fenêtre";
    HIDDEN_DETAIL = "When TurboCord starts with the session." | "Quand TurboCord démarre avec la session.";
    AUTOSTART_FAILED = "This could not be changed on this system." | "Ce réglage n’a pas pu être changé sur ce système.";
    NOTIFY_GROUP = "Notifications" | "Notifications";
    NOTIFY = "Show notifications" | "Afficher les notifications";
    NOTIFY_DETAIL = "None is shown for the conversation in front of you, nor while your status is Do Not Disturb." | "Aucune pour la conversation que vous avez sous les yeux, ni quand votre statut est Ne pas déranger.";
    SOUND = "Play a sound" | "Jouer un son";
    CONTENT = "Show what was written" | "Montrer ce qui est écrit";
    CONTENT_DETAIL = "Otherwise, only who writes and where." | "Sinon, seulement qui écrit et où.";
    BADGE = "Count mentions on the icon and in the title" | "Compter les mentions sur l’icône et dans le titre";
    TRY = "Send a test notification" | "Envoyer une notification d’essai";
    TRY_TEXT = "Notifications work." | "Les notifications fonctionnent.";
}
