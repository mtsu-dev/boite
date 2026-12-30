//! The words of the canvas, by the names that its page has for them: those of `strings/{en,fr}/design.ts`.

use crate::{
    texts::{CANCEL, CLOSE, Text},
    words::Words,
};
use serde_json::{Map, Value};

const ALL: &[(&str, Text)] = &[
    ("cancel", CANCEL),
    ("close", CLOSE),
    ("heading", Text("Design", "Design")),
    ("emptyTitle", Text("No designs in this checkout yet", "Aucun design dans ce dépôt pour le moment")),
    (
        "emptyBody",
        Text(
            "Create an artboard canvas or import from Figma (.fig / URL / clipboard) or Claude Design (.zip / .html).",
            "Créez un canvas ou importez depuis Figma (.fig / URL / presse-papiers) ou Claude Design (.zip / .html).",
        ),
    ),
    ("newDesign", Text("New design", "Nouveau design")),
    ("newDesignTitle", Text("New design title", "Titre du nouveau design")),
    ("newDesignPlaceholder", Text("Landing page redesign", "Refonte page accueil")),
    ("create", Text("Create", "Créer")),
    ("createFromProject", Text("Seed tokens from repo", "Importer les tokens du dépôt")),
    ("import", Text("Import", "Importer")),
    ("importTooLarge", Text("Choose a file up to 25 MB.", "Choisissez un fichier de 25 Mo maximum.")),
    ("importTitle", Text("Import into Boite Design", "Importer dans Boite Design")),
    (
        "importDropHint",
        Text(
            "Drop a .fig, .zip, or .html file here, or paste from Figma (Ctrl+V)",
            "Déposez un fichier .fig, .zip ou .html ici, ou collez depuis Figma (Ctrl+V)",
        ),
    ),
    ("importTabFile", Text("File (.fig / .zip / .html)", "Fichier (.fig / .zip / .html)")),
    ("importTabFigmaUrl", Text("Figma URL", "URL Figma")),
    ("importTabHtml", Text("HTML / Paste", "HTML / Coller")),
    (
        "importFileLabel",
        Text("Choose .fig, Claude Design .zip, or .html", "Choisir un .fig, .zip Claude Design ou .html"),
    ),
    ("importFigmaUrlLabel", Text("Figma design URL", "URL de design Figma")),
    ("importFigmaUrlPlaceholder", Text("https://www.figma.com/design/...", "https://www.figma.com/design/...")),
    (
        "importFigmaTokenLabel",
        Text("Figma token (optional if FIGMA_TOKEN is set)", "Jeton Figma (optionnel si FIGMA_TOKEN est défini)"),
    ),
    ("importFigmaTokenPlaceholder", Text("figd_...", "figd_...")),
    ("importHtmlLabel", Text("HTML or Figma clipboard markup", "HTML ou extrait presse-papiers Figma")),
    (
        "importHtmlPlaceholder",
        Text("<section data-artboard=\"Home\">...</section>", "<section data-artboard=\"Accueil\">...</section>"),
    ),
    ("importTitleLabel", Text("Design title (optional)", "Titre du design (optionnel)")),
    ("importAction", Text("Import design", "Importer le design")),
    ("importing", Text("Importing", "Import en cours")),
    ("extractSystem", Text("Extract repo tokens", "Extraire les tokens du dépôt")),
    (
        "extractDone",
        Text(
            "Extracted {count} tokens from project stylesheets.",
            "{count} tokens extraits des feuilles de style du projet.",
        ),
    ),
    ("addFrame", Text("Add artboard", "Ajouter un écran")),
    ("frameDesktop", Text("Desktop (1280×800)", "Bureau (1280×800)")),
    ("frameTablet", Text("Tablet (820×1080)", "Tablette (820×1080)")),
    ("frameMobile", Text("Mobile (390×844)", "Mobile (390×844)")),
    ("toolSelect", Text("Select & move (V)", "Sélectionner et déplacer (V)")),
    ("toolHand", Text("Pan canvas (H)", "Déplacer la vue (H)")),
    ("toolPick", Text("Pick @element for chat (C)", "Cibler @élément pour le chat (C)")),
    ("toolPin", Text("Drop feedback pin (P)", "Poser une épingle (P)")),
    ("toolDraw", Text("Sketch annotation (D)", "Annotation à main levée (D)")),
    ("toolEdit", Text("Direct edit element (E)", "Édition directe (E)")),
    ("inspector", Text("Inspector", "Inspecteur")),
    ("tabTweaks", Text("Tweaks", "Réglages")),
    ("tabEdit", Text("Direct Edit", "Édition")),
    ("tabPins", Text("Pins", "Épingles")),
    ("noTweaks", Text("No live CSS variable tweaks yet.", "Aucun réglage de variable CSS pour le moment.")),
    (
        "noSelection",
        Text(
            "Click any element in Direct Edit mode (E) to inspect or edit it inline. Double-click text to edit.",
            "Cliquez un élément en mode Édition directe (E) pour le modifier. Double-cliquez pour éditer le texte.",
        ),
    ),
    (
        "noPins",
        Text(
            "No feedback pins yet. Choose Pin (P) or Sketch (D) and click an artboard.",
            "Aucune épingle. Choisissez Épingle (P) ou Croquis (D) puis cliquez un écran.",
        ),
    ),
    ("sendPin", Text("Attach pin to message", "Joindre l'épingle au message")),
    ("sendPins", Text("Attach {count} pins to message", "Joindre {count} épingles au message")),
    ("sendPinsEmpty", Text("No open pins", "Aucune épingle ouverte")),
    ("pinAttached", Text("Pin attached to your message.", "Épingle jointe au message.")),
    ("pinsSent", Text("Attached {count} pins to your message.", "{count} épingles jointes au message.")),
    (
        "pinsLimited",
        Text(
            "Attached {count} of {total}. Each message holds up to {limit} pins.",
            "Épingles jointes au message\u{a0}: {count} sur {total}. Maximum de {limit} par message.",
        ),
    ),
    ("pickedAdded", Text("Referenced {label} in chat composer.", "{label} ajouté au champ de message.")),
    ("pinPrompt", Text("Leave a note for the agent", "Laisser une note pour l'agent")),
    ("pinAdd", Text("Add pin", "Ajouter")),
    ("pinResolve", Text("Resolve", "Résoudre")),
    ("pinReopen", Text("Reopen", "Rouvrir")),
    ("pinDelete", Text("Delete pin", "Supprimer")),
    ("zoomIn", Text("Zoom in", "Zoomer")),
    ("zoomOut", Text("Zoom out", "Dézoomer")),
    ("zoomFit", Text("Fit all artboards (1)", "Ajuster tous les écrans (1)")),
    ("zoomReset", Text("Reset zoom to 100% (0)", "Zoom 100\u{a0}% (0)")),
    ("shortcuts", Text("Canvas shortcuts", "Raccourcis du canvas")),
    ("shortcutPan", Text("Space + drag or trackpad scroll to pan", "Espace + glisser ou pavé tactile pour déplacer")),
    ("shortcutZoom", Text("Mouse wheel, pinch, or +/- to zoom", "Molette, pincement ou +/- pour zoomer")),
    ("shortcutFit", Text("1 to fit all, 0 for 100%", "1 pour tout cadrer, 0 pour 100\u{a0}%")),
    (
        "shortcutTools",
        Text(
            "V Select · H Pan · C Pick · P Pin · D Sketch · E Edit",
            "V Sélect · H Main · C Cibler · P Épingle · D Croquis · E Éditer",
        ),
    ),
    ("shortcutPaste", Text("Ctrl+V to paste directly from Figma", "Ctrl+V pour coller directement depuis Figma")),
    ("frameOpenSource", Text("Open HTML file", "Ouvrir le fichier HTML")),
    ("frameBezel", Text("Toggle device frame", "Afficher le cadre appareil")),
    ("frameCopySuffix", Text("Copy", "copie")),
    ("frameDuplicate", Text("Duplicate artboard", "Dupliquer l'écran")),
    ("frameDelete", Text("Delete artboard", "Supprimer l'écran")),
    ("editText", Text("Text", "Texte")),
    ("editColor", Text("Text color", "Couleur du texte")),
    ("editBackground", Text("Background", "Arrière-plan")),
    ("editFontSize", Text("Font size", "Taille")),
    ("editFontWeight", Text("Weight", "Graisse")),
    ("editPadding", Text("Padding", "Marges internes")),
    ("editGap", Text("Gap", "Espacement")),
    ("editRadius", Text("Corner radius", "Rayon")),
    ("editContrastLow", Text("Low", "Faible")),
    (
        "editInterrupted",
        Text(
            "The design changed before the edit finished. Check the latest version and retry.",
            "Le design a changé pendant la modification. Vérifiez la dernière version et réessayez.",
        ),
    ),
    (
        "editMissing",
        Text(
            "Could not save your edit. \"{title}\" is no longer available.",
            "Modification non enregistrée. «\u{a0}{title}\u{a0}» n'est plus disponible.",
        ),
    ),
    (
        "editScriptedDisabled",
        Text(
            "Direct Edit is disabled for artboards with scripts. Edit the source file or ask the agent instead.",
            "L'édition directe est désactivée pour les écrans contenant des scripts. Modifiez le fichier source ou demandez à l'agent.",
        ),
    ),
    ("editContrast", Text("Contrast", "Contraste")),
    ("editDuplicate", Text("Duplicate", "Dupliquer")),
    ("editDelete", Text("Delete", "Supprimer")),
    ("editUndo", Text("Undo", "Annuler")),
    ("editRedo", Text("Redo", "Rétablir")),
    ("loading", Text("Loading design", "Chargement du design")),
    ("minimap", Text("Canvas overview (double-click to fit)", "Aperçu du canvas (double-clic pour cadrer)")),
    ("selectDesign", Text("Switch design", "Changer de design")),
    ("deleteDesign", Text("Delete design", "Supprimer le design")),
    ("deleteConfirm", Text("Delete \"{title}\"?", "Supprimer «\u{a0}{title}\u{a0}»\u{a0}?")),
    ("sourceBadge", Text("Imported from {source}", "Importé depuis {source}")),
    ("noFramesTitle", Text("No artboards in this design", "Aucun écran dans ce design")),
    (
        "noFramesBody",
        Text(
            "Add a desktop, tablet, or mobile artboard to start designing.",
            "Ajoutez un écran bureau, tablette ou mobile pour commencer.",
        ),
    ),
    ("actionFailed", Text("Design action failed: {reason}", "Action design échouée\u{a0}: {reason}")),
    ("closeInspector", Text("Close inspector", "Fermer l'inspecteur")),
];

pub fn all(words: &Words) -> Map<String, Value> {
    ALL.iter().map(|(name, text)| ((*name).into(), crate::chords::here(words.say(*text)).into())).collect()
}
