(function () {
    const STORAGE_KEY = "phien_en_accent";
    let currentAccent = localStorage.getItem(STORAGE_KEY) || "en-US";

    function updateAccentLabel() {
        const label = document.getElementById("voice-accent-label");
        if (label) {
            label.textContent = currentAccent;
        }
    }

    window.toggleAccent = function () {
        currentAccent = currentAccent === "en-US" ? "en-GB" : "en-US";
        localStorage.setItem(STORAGE_KEY, currentAccent);
        updateAccentLabel();
    };

    window.speakWord = function (text, accentOverride) {
        if (!text || !("speechSynthesis" in window)) {
            return;
        }
        const lang = accentOverride || currentAccent;
        window.speechSynthesis.cancel();
        const utterance = new SpeechSynthesisUtterance(text);
        utterance.lang = lang;
        utterance.rate = 0.94;

        const voices = window.speechSynthesis.getVoices();
        const exact = voices.find((v) => v.lang === lang);
        const fallback = voices.find((v) => v.lang.startsWith("en"));
        if (exact) {
            utterance.voice = exact;
        } else if (fallback) {
            utterance.voice = fallback;
        }

        window.speechSynthesis.speak(utterance);
    };

    window.revealAnswer = function () {
        const answer = document.getElementById("card-answer");
        const revealWrapper = document.getElementById("reveal-wrapper");
        if (answer) {
            answer.classList.remove("hidden");
        }
        if (revealWrapper) {
            revealWrapper.classList.add("hidden");
        }
    };

    window.loadSnapshotFile = function (input) {
        const file = input.files && input.files[0];
        if (!file) return;
        const reader = new FileReader();
        reader.onload = function (evt) {
            const textarea = document.getElementById("snapshot-json-input");
            if (textarea && typeof evt.target.result === "string") {
                textarea.value = evt.target.result;
            }
        };
        reader.readAsText(file);
    };

    document.addEventListener("keydown", function (event) {
        const tag = (event.target && event.target.tagName) || "";
        if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") {
            return;
        }
        if (event.metaKey || event.ctrlKey || event.altKey) {
            return;
        }

        const studyCard = document.querySelector("[data-study-card='true']");
        if (!studyCard) {
            return;
        }

        const answer = document.getElementById("card-answer");
        const isRevealed = answer && !answer.classList.contains("hidden");

        if (event.code === "Space" && !isRevealed) {
            event.preventDefault();
            window.revealAnswer();
            return;
        }

        if (event.key === "a" || event.key === "A") {
            const speakBtn = document.getElementById("speak-word-btn");
            if (speakBtn) {
                event.preventDefault();
                speakBtn.click();
            }
            return;
        }

        if (isRevealed && ["1", "2", "3", "4"].includes(event.key)) {
            const ratingBtn = studyCard.querySelector(
                `button[data-rating-key="${event.key}"]`
            );
            if (ratingBtn) {
                event.preventDefault();
                ratingBtn.click();
            }
        }
    });

    document.addEventListener("DOMContentLoaded", updateAccentLabel);
})();
