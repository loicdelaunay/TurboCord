//! What messages written by the server say. Each follows the name of someone.

use super::texts;

texts! {
    added(name) = "added {name} to the group." | "a ajouté {name} au groupe.";
    removed(name) = "removed {name} from the group." | "a retiré {name} du groupe.";
    LEFT = "left the group." | "a quitté le groupe.";
    CALL = "started a call." | "a lancé un appel.";
    call_lasted(time) = "started a call that lasted {time}." | "a lancé un appel qui a duré {time}.";
    CALL_SHORT = "started a call that lasted less than a minute." | "a lancé un appel qui a duré moins d’une minute.";
    CALL_MISSED = "called, and you did not answer." | "a appelé, sans réponse de votre part.";
    CALL_UNANSWERED = "called, and nobody answered." | "a appelé, et personne n’a répondu.";
    renamed(name) = "changed the name of the group: {name}." | "a changé le nom du groupe : {name}.";
    ICON = "changed the icon of the group." | "a changé l’icône du groupe.";
    PINNED = "pinned a message to this channel." | "a épinglé un message dans ce salon.";
    JOINED = "just joined the server. Say hello!" | "vient d’arriver sur le serveur. Dites bonjour !";
    BOOST = "just boosted the server!" | "vient de booster le serveur !";
    boost_times(count) = "just boosted the server {count} times!" | "vient de booster le serveur {count} fois !";
    boost_level(level) = "just boosted the server, which reached level {level}!" | "vient de booster le serveur, qui atteint le niveau {level} !";
    followed(name) = "added {name} to this channel: its most important updates will show up here." | "a ajouté {name} à ce salon : ses nouvelles importantes apparaîtront ici.";
    thread(name) = "started a thread: {name}." | "a ouvert un fil : {name}.";
    AUTOMOD = "was stopped by AutoMod, which blocked this message." | "a été arrêté par AutoMod, qui a bloqué ce message.";
    poll_result(question) = "asked a question, and the poll has ended: {question}" | "avait posé une question, et le sondage est terminé : {question}";
    UNKNOWN = "did something that this version of TurboCord does not know how to show." | "a fait quelque chose que cette version de TurboCord ne sait pas montrer.";
}
