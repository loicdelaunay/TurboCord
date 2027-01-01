# À faire

[English](../ROADMAP.md)

Ce qui est décidé et pas encore terminé, dans l'ordre prévu. Ce qui est coché est fait. Ce qui
existe déjà est décrit dans le [README](README.md).

Comment ce sera fait, dans quel ordre et avec quelles limites : [le plan](VOICE.md).

## 1. La voix

**Serveur (`turbocord-server`)**
- [x] Salons vocaux : entrer, sortir, voir qui est là, déplacer et déconnecter quelqu'un
- [x] Connexion vocale compatible avec le protocole de Discord : la même application doit
      marcher des deux côtés
- [x] Relais du son sans le décoder ni le mélanger, pour qu'un petit VPS suffise
- [x] Appels en message privé et en groupe
- [x] Permissions : se connecter, parler, couper le micro ou le son des autres, priorité
- [x] Limites réglables : débit, nombre de personnes par salon et pour tout le serveur
- [x] Port UDP à ouvrir : Docker, systemd, pare-feu, et le guide d'hébergement
- [x] La voix par HTTPS là où un réseau bloque l'UDP

**Application**
- [x] Rejoindre un salon vocal sur votre propre serveur
- [x] La même chose sur Discord : rejoint une première fois depuis Windows ; à utiliser davantage
- [x] Choix du micro et de la sortie, touche pour parler, réduction de bruit
- [x] Chiffrement de bout en bout de tous les appels
- [x] Durée de l'appel, au-dessus de votre nom
- [x] Volume de chaque personne réglable de 0 à 400 %

- [ ] Essayer de vrais micros et casques, Windows, macOS et Wayland
- [x] Appels privés et de groupe sur votre propre serveur : sonner, répondre, refuser
- [x] La conversation écrite d'un salon vocal
- [ ] Conférences
- [ ] Une réduction de bruit plus forte au choix, elle aussi libre : Krisp ne l'est pas, il ne peut donc
      pas venir avec TurboCord. Aujourd'hui, c'est RNNoise

## 2. La vidéo et le partage d'écran

**Serveur (`turbocord-server`)**
- [x] Relais de la caméra et du partage d'écran, sans les réencoder
- [x] N'envoyer à chacun que ce qu'il regarde, dans la qualité que sa connexion supporte
- [x] Permission « Vidéo », et limites de qualité et de débit réglables

**Application**
- [x] Caméra, partage d'une fenêtre ou de l'écran, avec le son
- [x] Regarder un ou plusieurs écrans dans un volet de la vue partagée, dans toute la fenêtre, en plein écran
- [x] Le codec de Cisco, téléchargé après une question, là où le système n'en a pas
- [ ] Pareil sur Discord : écrit, mais personne ne l'a encore essayé
- [ ] Essayer de vraies caméras, Windows, macOS et Wayland, et les codecs des systèmes
- [ ] Décodage par la carte graphique : écrit, jamais exécuté
- [ ] Dessiner sans le détour par la mémoire de l'ordinateur
