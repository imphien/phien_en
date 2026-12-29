(function () {
    const STORAGE_KEY = "phien_en_accent";
    const VOICE_NAME_KEY = "phien_en_voice_name";
    let currentAccent = localStorage.getItem(STORAGE_KEY) || "en-US";
    // Default to crystal-clear cloud MP3 voice instead of raspy macOS system voices
    let selectedVoiceName = localStorage.getItem(VOICE_NAME_KEY) || "cloud:en-US";
    let activeAudioPlayer = null;
    let hintRevealedCount = 0;
    let wrongAttempts = 0;
    let activeRecognition = null;
    let isListening = false;

    const CLOUD_VOICES = [
        { id: "cloud:en-US", label: "Giọng Mỹ rõ nét (US)", lang: "en-US" },
        { id: "cloud:en-GB", label: "Giọng Anh rõ nét (UK)", lang: "en-GB" },
        { id: "cloud:en-AU", label: "Giọng Úc rõ nét (AU)", lang: "en-AU" }
    ];

    const NOVELTY_VOICES = new Set([
        "albert", "bad news", "bahh", "bells", "boing", "bubbles", "cellos",
        "eddy", "flo", "fred", "good news", "grandma", "grandpa", "jester",
        "junior", "kathy", "organ", "ralph", "reed", "rocko", "sandy",
        "shelley", "superstar", "trinoids", "whisper", "wobble", "zarvox"
    ]);

    const PREFERRED_VOICE_PATTERNS = [
        "google us english",
        "google uk english female",
        "google uk english male",
        "ava (enhanced)",
        "zoe (enhanced)",
        "samantha (enhanced)",
        "daniel (enhanced)",
        "samantha",
        "karen",
        "daniel",
        "moira",
        "serena",
        "tessa",
        "allison",
        "ava",
        "zoe",
        "nicky",
        "aaron",
        "natural"
    ];

    function voiceScore(v) {
        const name = (v.name || "").toLowerCase();
        for (let i = 0; i < PREFERRED_VOICE_PATTERNS.length; i++) {
            if (name.includes(PREFERRED_VOICE_PATTERNS[i])) {
                return 100 - i;
            }
        }
        if (name.includes("google") || name.includes("natural") || name.includes("enhanced") || name.includes("premium")) {
            return 60;
        }
        return 10;
    }

    function getCleanEnglishVoices() {
        if (!("speechSynthesis" in window)) return [];
        const all = window.speechSynthesis.getVoices() || [];
        const enVoices = all.filter(function (v) {
            if (!v.lang || !v.lang.toLowerCase().startsWith("en")) return false;
            const lower = (v.name || "").toLowerCase();
            for (const bad of NOVELTY_VOICES) {
                if (lower === bad || lower.startsWith(bad + " ")) return false;
            }
            return true;
        });

        enVoices.sort(function (a, b) {
            return voiceScore(b) - voiceScore(a) || a.name.localeCompare(b.name);
        });
        return enVoices;
    }

    function shortLangTag(lang) {
        const l = (lang || "").toUpperCase();
        if (l.includes("GB") || l.includes("UK")) return "UK";
        if (l.includes("AU")) return "AU";
        if (l.includes("IE")) return "IE";
        if (l.includes("US")) return "US";
        return l.slice(0, 5);
    }

    function getAllVoiceOptions() {
        const localVoices = getCleanEnglishVoices().map(function (v) {
            return {
                id: "local:" + v.name,
                label: `${v.name} (${shortLangTag(v.lang)})`,
                lang: v.lang || "en-US",
                voiceObj: v
            };
        });
        return CLOUD_VOICES.concat(localVoices);
    }

    function populateVoicePicker() {
        const options = getAllVoiceOptions();
        const select = document.getElementById("voice-select");
        const mobileLabel = document.getElementById("voice-accent-label-mobile");

        // Migrate any old bare voice name or invalid choice to clear cloud US voice
        let active = options.find((o) => o.id === selectedVoiceName);
        if (!active) {
            active = CLOUD_VOICES[0];
            selectedVoiceName = active.id;
            currentAccent = active.lang;
            localStorage.setItem(VOICE_NAME_KEY, selectedVoiceName);
            localStorage.setItem(STORAGE_KEY, currentAccent);
        } else {
            currentAccent = active.lang;
            localStorage.setItem(STORAGE_KEY, currentAccent);
        }

        if (select) {
            select.innerHTML = options
                .map(function (o) {
                    const sel = o.id === selectedVoiceName ? "selected" : "";
                    return `<option value="${o.id.replace(/"/g, "&quot;")}" ${sel}>${o.label}</option>`;
                })
                .join("");
        }

        if (mobileLabel) {
            mobileLabel.textContent = shortLangTag(active.lang);
        }
    }

    function updateAccentLabel() {
        populateVoicePicker();
    }

    function normalizeWord(str) {
        return (str || "")
            .toLowerCase()
            .replace(/[^a-z0-9\s]/g, " ")
            .replace(/\s+/g, " ")
            .trim();
    }

    function levenshtein(a, b) {
        const m = a.length;
        const n = b.length;
        if (m === 0) return n;
        if (n === 0) return m;
        const dp = Array.from({ length: m + 1 }, () => new Array(n + 1).fill(0));
        for (let i = 0; i <= m; i++) dp[i][0] = i;
        for (let j = 0; j <= n; j++) dp[0][j] = j;
        for (let i = 1; i <= m; i++) {
            for (let j = 1; j <= n; j++) {
                const cost = a[i - 1] === b[j - 1] ? 0 : 1;
                dp[i][j] = Math.min(
                    dp[i - 1][j] + 1,
                    dp[i][j - 1] + 1,
                    dp[i - 1][j - 1] + cost
                );
            }
        }
        return dp[m][n];
    }

    function similarityScore(spoken, target) {
        const s = normalizeWord(spoken);
        const t = normalizeWord(target);
        if (!s || !t) return 0;
        if (s === t) return 100;
        // Also check if spoken sentence contains the exact target word
        const tokens = s.split(" ");
        if (!t.includes(" ") && tokens.includes(t)) return 100;
        const dist = levenshtein(s, t);
        const maxLen = Math.max(s.length, t.length);
        return Math.max(0, Math.round(((maxLen - dist) / maxLen) * 100));
    }

    function stopPronunciationCheck() {
        if (activeRecognition) {
            try {
                activeRecognition.abort();
            } catch (_) {}
            activeRecognition = null;
        }
        isListening = false;
        const btn = document.getElementById("pronunciation-btn");
        const label = document.getElementById("pronunciation-btn-label");
        if (btn) btn.classList.remove("mic-listening");
        if (label) label.textContent = "Kiểm tra phát âm";
    }

    function getTargetWord() {
        const card = document.querySelector("[data-study-card='true']");
        return card ? (card.dataset.targetWord || "").trim() : "";
    }

    function focusStudyInput() {
        const input = document.getElementById("study-answer-input");
        if (input && !input.closest(".hidden")) {
            input.focus();
        }
    }

    window.selectVoiceByName = function (id) {
        const options = getAllVoiceOptions();
        const chosen = options.find((o) => o.id === id);
        if (!chosen) return;
        selectedVoiceName = chosen.id;
        currentAccent = chosen.lang || "en-US";
        localStorage.setItem(VOICE_NAME_KEY, selectedVoiceName);
        localStorage.setItem(STORAGE_KEY, currentAccent);
        populateVoicePicker();
        window.speakWord("Hello! Let's practice English together.");
    };

    window.previewSelectedVoice = function () {
        window.speakWord("Hello! Nice to meet you. Let's practice English today.");
    };

    window.cycleVoice = function () {
        const options = CLOUD_VOICES;
        const idx = options.findIndex((o) => o.id === selectedVoiceName);
        const next = options[(idx + 1) % options.length];
        window.selectVoiceByName(next.id);
    };

    window.toggleAccent = function () {
        window.cycleVoice();
    };

    function stopAllSpeech() {
        if (activeAudioPlayer) {
            try {
                activeAudioPlayer.pause();
                activeAudioPlayer.currentTime = 0;
            } catch (_) {}
            activeAudioPlayer = null;
        }
        if ("speechSynthesis" in window) {
            window.speechSynthesis.cancel();
        }
    }
    window.stopAllSpeech = stopAllSpeech;

    function speakWithBrowserFallback(text, lang) {
        if (!text || !("speechSynthesis" in window)) return;
        window.speechSynthesis.cancel();
        const utterance = new SpeechSynthesisUtterance(text);
        utterance.rate = 0.95;
        utterance.volume = 1.0;

        const voices = getCleanEnglishVoices();
        let chosen = null;
        if (selectedVoiceName.startsWith("local:") && !lang) {
            const rawName = selectedVoiceName.slice("local:".length);
            chosen = voices.find((v) => v.name === rawName) || null;
        }
        if (!chosen && lang) {
            chosen = voices.find((v) => v.lang.toLowerCase().startsWith(lang.toLowerCase())) || null;
        }
        if (!chosen) {
            chosen = voices[0] || null;
        }

        if (chosen) {
            utterance.voice = chosen;
            utterance.lang = chosen.lang;
        } else {
            utterance.lang = lang || currentAccent || "en-US";
        }
        window.speechSynthesis.speak(utterance);
    }

    window.speakWord = function (text, accentOverride) {
        if (!text) return;
        stopAllSpeech();

        const useCloud = selectedVoiceName.startsWith("cloud:") || Boolean(accentOverride);
        if (useCloud) {
            const lang = accentOverride || selectedVoiceName.slice("cloud:".length) || currentAccent || "en-US";
            const url = `/api/tts?lang=${encodeURIComponent(lang)}&text=${encodeURIComponent(text)}`;
            const audio = new Audio(url);
            audio.volume = 1.0;
            activeAudioPlayer = audio;
            audio.play().catch(function () {
                speakWithBrowserFallback(text, lang);
            });
            return;
        }

        speakWithBrowserFallback(text, accentOverride || null);
    };

    window.revealHintLetter = function () {
        const target = getTargetWord();
        const box = document.getElementById("hint-mask-box");
        if (!target || !box) return;

        hintRevealedCount += 1;
        let lettersShown = 0;
        let output = "";
        for (const ch of target) {
            if (/[a-zA-Z0-9]/.test(ch)) {
                if (lettersShown < hintRevealedCount) {
                    output += ch;
                } else {
                    output += "*";
                }
                lettersShown += 1;
            } else {
                output += ch;
            }
        }
        box.textContent = output;
        focusStudyInput();
    };

    function showAnswerSection(status, userTyped) {
        const target = getTargetWord();
        const quizControls = document.getElementById("quiz-controls");
        const maskedExample = document.getElementById("prompt-masked-example");
        const answer = document.getElementById("card-answer");
        const banner = document.getElementById("quiz-result-banner");
        const input = document.getElementById("study-answer-input");

        if (input) input.blur();
        if (quizControls) quizControls.classList.add("hidden");
        if (maskedExample) maskedExample.classList.add("hidden");
        if (answer) answer.classList.remove("hidden");

        if (banner) {
            banner.classList.remove(
                "hidden",
                "bg-emerald-50",
                "text-emerald-800",
                "border",
                "border-emerald-200",
                "bg-rose-50",
                "text-rose-800",
                "border-rose-200",
                "bg-amber-50",
                "text-amber-800",
                "border-amber-200"
            );

            if (status === "correct") {
                banner.classList.add("bg-emerald-50", "text-emerald-800", "border", "border-emerald-200");
                banner.textContent = "✓ Chính xác! Bạn có thể bấm Kiểm tra phát âm hoặc chọn mức nhớ bên dưới.";
            } else if (status === "wrong") {
                banner.classList.add("bg-rose-50", "text-rose-800", "border", "border-rose-200");
                banner.textContent = userTyped
                    ? `✗ Chưa đúng — Bạn nhập "${userTyped}"`
                    : "✗ Chưa nhập đáp án";
            } else {
                banner.classList.add("bg-amber-50", "text-amber-800", "border", "border-amber-200");
                banner.textContent = "Xem đáp án và thử đọc lại từ này nhé.";
            }
        }

        if (target) {
            window.speakWord(target);
        }
    }

    window.checkTypedAnswer = function () {
        const target = getTargetWord();
        const input = document.getElementById("study-answer-input");
        const errorBox = document.getElementById("quiz-inline-error");
        const typed = input ? input.value.trim() : "";

        if (!typed) {
            if (input) {
                input.focus();
                input.classList.add("border-rose-400");
                setTimeout(() => input.classList.remove("border-rose-400"), 600);
            }
            return;
        }

        const isCorrect = normalizeWord(typed) === normalizeWord(target);
        if (isCorrect) {
            if (errorBox) errorBox.classList.add("hidden");
            showAnswerSection("correct", typed);
            return;
        }

        // Wrong answer: DO NOT reveal answer yet — let user retry as many times as needed
        wrongAttempts += 1;
        if (errorBox) {
            errorBox.classList.remove("hidden");
            errorBox.textContent = `✗ Chưa đúng (lần thử ${wrongAttempts}) — Thử nhập lại, dùng Gợi ý hoặc bấm KHÔNG BIẾT để xem đáp án.`;
        }
        if (input) {
            input.classList.add("border-rose-400");
            setTimeout(() => input.classList.remove("border-rose-400"), 700);
            input.focus();
            input.select();
        }
    };

    window.markDontKnow = function () {
        showAnswerSection("unknown", "");
    };

    window.revealAnswer = function () {
        showAnswerSection("unknown", "");
    };

    function renderPronunciationMessage(type, htmlText) {
        const box = document.getElementById("pronunciation-result");
        if (!box) return;
        box.classList.remove(
            "hidden",
            "bg-white",
            "border-[#cdeae5]",
            "text-[#0a3d3b]",
            "bg-emerald-50",
            "border-emerald-200",
            "text-emerald-800",
            "bg-amber-50",
            "border-amber-200",
            "text-amber-800",
            "bg-rose-50",
            "border-rose-200",
            "text-rose-800"
        );
        if (type === "good") {
            box.classList.add("bg-emerald-50", "border-emerald-200", "text-emerald-800");
        } else if (type === "close") {
            box.classList.add("bg-amber-50", "border-amber-200", "text-amber-800");
        } else if (type === "bad") {
            box.classList.add("bg-rose-50", "border-rose-200", "text-rose-800");
        } else {
            box.classList.add("bg-white", "border-[#cdeae5]", "text-[#0a3d3b]");
        }
        box.innerHTML = htmlText;
    }

    function escapeHtml(str) {
        return (str || "")
            .replace(/&/g, "&amp;")
            .replace(/</g, "&lt;")
            .replace(/>/g, "&gt;")
            .replace(/"/g, "&quot;");
    }

    window.togglePronunciationCheck = function () {
        if (isListening) {
            stopPronunciationCheck();
            return;
        }

        const SpeechRecognition =
            window.SpeechRecognition || window.webkitSpeechRecognition;
        if (!SpeechRecognition) {
            renderPronunciationMessage(
                "bad",
                "Trình duyệt này chưa hỗ trợ nhận diện giọng nói. Hãy mở bằng <strong>Chrome</strong>, <strong>Edge</strong> hoặc <strong>Safari</strong>."
            );
            return;
        }

        const target = getTargetWord();
        if (!target) return;

        // Cancel TTS so mic doesn't hear speaker output
        if ("speechSynthesis" in window) {
            window.speechSynthesis.cancel();
        }

        const recognition = new SpeechRecognition();
        recognition.lang = currentAccent;
        recognition.interimResults = true;
        recognition.maxAlternatives = 5;
        recognition.continuous = false;

        activeRecognition = recognition;
        isListening = true;

        const btn = document.getElementById("pronunciation-btn");
        const label = document.getElementById("pronunciation-btn-label");
        if (btn) btn.classList.add("mic-listening");
        if (label) label.textContent = "Đang nghe...";

        renderPronunciationMessage(
            "info",
            `🎙 Đang nghe (${escapeHtml(currentAccent)})... Hãy đọc rõ từ <strong>"${escapeHtml(target)}"</strong>`
        );

        let gotFinal = false;

        recognition.onresult = function (event) {
            const result = event.results[event.results.length - 1];
            if (!result) return;

            if (!result.isFinal) {
                const interim = result[0] ? result[0].transcript : "";
                renderPronunciationMessage(
                    "info",
                    `🎙 Đang nghe: <span class="italic">"${escapeHtml(interim)}"</span>...`
                );
                return;
            }

            gotFinal = true;
            let bestScore = -1;
            let bestTranscript = "";

            for (let i = 0; i < result.length; i++) {
                const transcript = (result[i].transcript || "").trim();
                const score = similarityScore(transcript, target);
                if (score > bestScore) {
                    bestScore = score;
                    bestTranscript = transcript;
                }
            }

            stopPronunciationCheck();

            if (bestScore >= 90) {
                renderPronunciationMessage(
                    "good",
                    `<div class="font-bold text-sm">✓ Phát âm chuẩn! (${bestScore}%)</div><div class="mt-0.5">Hệ thống nghe được: <strong>"${escapeHtml(bestTranscript)}"</strong></div>`
                );
            } else if (bestScore >= 70) {
                renderPronunciationMessage(
                    "close",
                    `<div class="font-bold text-sm">~ Gần đúng (${bestScore}%)</div><div class="mt-0.5">Hệ thống nghe được: <strong>"${escapeHtml(bestTranscript)}"</strong> — Thử đọc rõ trọng âm hơn nhé!</div>`
                );
            } else {
                renderPronunciationMessage(
                    "bad",
                    `<div class="font-bold text-sm">✗ Chưa khớp (${bestScore}%)</div><div class="mt-0.5">Hệ thống nghe được: <strong>"${escapeHtml(bestTranscript)}"</strong> — Bấm Nghe mẫu rồi thử lại nhé!</div>`
                );
            }
        };

        recognition.onerror = function (event) {
            stopPronunciationCheck();
            if (event.error === "not-allowed" || event.error === "service-not-allowed") {
                renderPronunciationMessage(
                    "bad",
                    "Chưa có quyền dùng Microphone. Hãy bấm cho phép Micro trên thanh địa chỉ trình duyệt."
                );
            } else if (event.error === "no-speech") {
                renderPronunciationMessage(
                    "close",
                    "Không nghe thấy giọng đọc. Bấm lại nút <strong>Kiểm tra phát âm</strong> và đọc to rõ hơn nhé."
                );
            } else if (event.error !== "aborted") {
                renderPronunciationMessage(
                    "bad",
                    `Không thể nhận diện giọng nói (${escapeHtml(event.error)}). Hãy thử lại.`
                );
            }
        };

        recognition.onend = function () {
            if (isListening && !gotFinal) {
                stopPronunciationCheck();
            }
        };

        try {
            recognition.start();
        } catch (err) {
            stopPronunciationCheck();
            renderPronunciationMessage("bad", "Không thể bật micro. Hãy thử lại.");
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

    window.selectLevelFilter = function (btn, level) {
        const input = document.getElementById("library-level-input");
        if (!input) return;
        input.value = level;

        document.querySelectorAll("[data-level-pill]").forEach(function (el) {
            el.classList.remove("ff-level-pill-active");
        });
        if (btn) {
            btn.classList.add("ff-level-pill-active");
        }

        input.dispatchEvent(new Event("change", { bubbles: true }));
    };

    window.resetLibraryFilters = function () {
        const q = document.getElementById("library-search-input");
        const cat = document.getElementById("library-category-select");
        const allBtn = document.querySelector('[data-level-pill=""]');
        if (q) q.value = "";
        if (cat) cat.value = "";
        window.selectLevelFilter(allBtn, "");
    };

    window.setActiveReviewTab = function (btn) {
        const container = document.getElementById("review-filter-tabs");
        if (!container) return;
        container.querySelectorAll(".ff-level-pill").forEach(function (el) {
            el.classList.remove("ff-level-pill-active");
        });
        if (btn) btn.classList.add("ff-level-pill-active");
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

        if (isRevealed && (event.key === "a" || event.key === "A")) {
            const speakBtn = document.getElementById("speak-word-btn");
            if (speakBtn) {
                event.preventDefault();
                speakBtn.click();
            }
            return;
        }

        if (isRevealed && (event.key === "m" || event.key === "M")) {
            event.preventDefault();
            window.togglePronunciationCheck();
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

    function syncDynamicItemCounts() {
        document.querySelectorAll("[data-count-display]").forEach(function (label) {
            const key = label.getAttribute("data-count-display");
            const suffix = label.getAttribute("data-count-suffix") || "";
            if (!key) return;
            const remaining = document.querySelectorAll(`[data-count-item="${key}"]`).length;
            label.textContent = suffix ? `${remaining} ${suffix}` : String(remaining);
            if (remaining === 0) {
                const emptyBox = document.querySelector(`[data-empty-state="${key}"]`);
                if (emptyBox) emptyBox.classList.remove("hidden");
            }
        });
    }

    document.addEventListener("htmx:beforeSwap", function () {
        stopPronunciationCheck();
    });

    document.addEventListener("htmx:afterSwap", function (evt) {
        if (evt.detail && evt.detail.target && evt.detail.target.id === "study-stage") {
            hintRevealedCount = 0;
            wrongAttempts = 0;
            focusStudyInput();
        }
        syncDynamicItemCounts();
    });

    document.addEventListener("htmx:afterSettle", function () {
        syncDynamicItemCounts();
    });

    // Reload fresh server data if browser restores a stale page from bfcache (Back/Forward button)
    window.addEventListener("pageshow", function (event) {
        if (event.persisted) {
            window.location.reload();
        }
    });

    if ("speechSynthesis" in window) {
        window.speechSynthesis.onvoiceschanged = populateVoicePicker;
    }

    document.addEventListener("DOMContentLoaded", function () {
        updateAccentLabel();
        focusStudyInput();
    });
})();
