(function () {
    const dataEl = document.getElementById('reading-passage-data');
    if (!dataEl) return;

    const decksEl = document.getElementById('reading-custom-decks-data');
    const initialCustomDecks = decksEl ? JSON.parse(decksEl.textContent || '[]') : [];

    const passage = JSON.parse(dataEl.textContent || '{}');
    const state = {
        id: passage.id,
        title: passage.title || '',
        paragraphs: passage.paragraphs || [],
        translations: passage.paragraph_translations || [],
        groups: passage.groups || [],
        userAnswers: Object.assign({}, passage.user_answers || {}),
        submitted: Boolean(passage.submitted),
        score: passage.last_score ?? null,
        showTranslation: false,
        translating: false,
        highlighterOn: false,
        explainingNums: new Set(),
        expandedExplainNums: new Set(),
        activeEvidence: null, // { paragraphIndex, quote, questionNumber }
        wrongCursor: -1,
        customDecks: Array.isArray(initialCustomDecks) ? initialCustomDecks : [],
        selectedDeckId: initialCustomDecks.length > 0 ? initialCustomDecks[0].id : '',
        lookupCache: new Map(),
        currentLookup: null,
        savedWordKeys: new Set(), // `${deckId}::${word.toLowerCase()}`
    };

    const allQuestions = () => state.groups.flatMap((g) => g.questions || []);

    function normalizeAns(raw) {
        return String(raw || '')
            .trim()
            .toLowerCase()
            .replace(/[’'".,;:?!()]/g, '')
            .replace(/\s+/g, ' ');
    }

    function isCorrectAnswer(expectedRaw, userRaw) {
        const user = normalizeAns(userRaw);
        if (!user) return false;
        const expected = String(expectedRaw || '').trim();
        if (!expected) return false;

        const variants = expected.split(/[\/|]/).map((s) => s.trim()).filter(Boolean);
        for (const v of variants) {
            const nv = normalizeAns(v);
            if (nv === user) return true;
            if (
                (nv === 'true' && user === 't') ||
                (nv === 'false' && user === 'f') ||
                (nv === 'not given' && (user === 'ng' || user === 'notgiven')) ||
                (nv === 'yes' && user === 'y') ||
                (nv === 'no' && user === 'n')
            ) {
                return true;
            }
        }
        return false;
    }

    function escapeHtml(str) {
        return String(str || '')
            .replace(/&/g, '&amp;')
            .replace(/</g, '&lt;')
            .replace(/>/g, '&gt;')
            .replace(/"/g, '&quot;')
            .replace(/'/g, '&#39;');
    }

    function computeWrongNumbers() {
        if (!state.submitted) return [];
        return allQuestions()
            .filter((q) => !isCorrectAnswer(q.answer, state.userAnswers[String(q.number)] || ''))
            .map((q) => q.number);
    }

    // Highlight an exact or fuzzy substring inside a paragraph HTML string
    function renderParagraphWithEvidence(text, pIdx) {
        const safe = escapeHtml(text);
        if (
            !state.activeEvidence ||
            !state.activeEvidence.quote ||
            (state.activeEvidence.paragraphIndex !== null &&
                state.activeEvidence.paragraphIndex !== undefined &&
                state.activeEvidence.paragraphIndex !== pIdx)
        ) {
            return safe;
        }

        const rawQuote = state.activeEvidence.quote.trim();
        if (rawQuote.length < 6) return safe;

        // Try exact case-insensitive match first
        const lowerText = text.toLowerCase();
        const lowerQuote = rawQuote.toLowerCase();
        let start = lowerText.indexOf(lowerQuote);
        let len = rawQuote.length;

        // Fallback: try matching first 40 chars or stripping quotes/ellipsis
        if (start === -1) {
            const cleaned = lowerQuote.replace(/^[“"'\s.]+|[”"'\s.]+$/g, '');
            start = lowerText.indexOf(cleaned);
            len = cleaned.length;
            if (start === -1 && cleaned.length > 30) {
                const prefix = cleaned.slice(0, 32);
                start = lowerText.indexOf(prefix);
                if (start !== -1) {
                    // Extend to end of sentence
                    const endDot = text.indexOf('.', start + prefix.length);
                    len = endDot !== -1 && endDot - start < 240 ? endDot - start + 1 : Math.min(cleaned.length, text.length - start);
                }
            }
        }

        if (start === -1) return safe;

        const before = escapeHtml(text.slice(0, start));
        const match = escapeHtml(text.slice(start, start + len));
        const after = escapeHtml(text.slice(start + len));
        return `${before}<mark class="reading-evidence-mark" id="active-evidence-mark">${match}</mark>${after}`;
    }

    function renderPassage() {
        const container = document.getElementById('passage-paragraphs');
        if (!container) return;

        container.innerHTML = state.paragraphs
            .map((para, idx) => {
                const isTargetPara =
                    state.activeEvidence && state.activeEvidence.paragraphIndex === idx;
                const trans = state.translations[idx] || '';
                const transBlock =
                    state.showTranslation && trans
                        ? `<p class="mt-2.5 pl-3.5 border-l-2 border-[#1eb8a6] text-[13.5px] leading-relaxed ff-body bg-[#eaf6f4]/60 py-2 pr-3 rounded-r-xl">${escapeHtml(trans)}</p>`
                        : '';

                return `
                    <div id="reading-para-${idx}"
                         data-para-index="${idx}"
                         class="reading-para-block rounded-2xl p-3 -mx-3 transition-all ${isTargetPara ? 'bg-amber-50/70 ring-2 ring-amber-300/80' : ''}">
                        <div class="flex items-start gap-3">
                            <span class="mt-1 shrink-0 text-[10px] font-extrabold px-1.5 py-0.5 rounded bg-[#f1f4f3] ff-muted select-none">
                                P${idx + 1}
                            </span>
                            <div class="flex-1 min-w-0">
                                <p class="reading-para-text text-[15.5px] leading-[1.82] text-[#172b2a]" style="font-family: Georgia, 'Times New Roman', serif;">
                                    ${renderParagraphWithEvidence(para, idx)}
                                </p>
                                ${transBlock}
                            </div>
                        </div>
                    </div>
                `;
            })
            .join('');
    }

    function renderTopBar() {
        const nav = document.getElementById('question-nav-pills');
        const qs = allQuestions();
        if (nav) {
            nav.innerHTML = qs
                .map((q) => {
                    const userVal = (state.userAnswers[String(q.number)] || '').trim();
                    let cls = 'bg-white border-[#dce5e3] text-[#4b5a59] hover:border-[#1eb8a6]';
                    if (state.submitted) {
                        const ok = isCorrectAnswer(q.answer, userVal);
                        cls = ok
                            ? 'bg-emerald-50 border-emerald-400 text-emerald-800 font-extrabold'
                            : 'bg-red-50 border-red-300 text-red-700 font-extrabold';
                    } else if (userVal) {
                        cls = 'bg-[#eaf6f4] border-[#1eb8a6] text-[#0a3d3b] font-extrabold';
                    }
                    return `
                        <button type="button"
                                onclick="scrollToQuestion(${q.number})"
                                class="w-8 h-8 shrink-0 rounded-lg border text-xs font-bold transition cursor-pointer ${cls}">
                            ${q.number}
                        </button>
                    `;
                })
                .join('');
        }

        const submitBtn = document.getElementById('btn-submit-reading');
        const resetBtn = document.getElementById('btn-reset-attempt');
        const nextWrongBtn = document.getElementById('btn-next-wrong');
        const explainWrongBtn = document.getElementById('btn-explain-wrong');
        const wrongBadge = document.getElementById('wrong-count-badge');
        const statusBadge = document.getElementById('status-badge');
        const scoreInline = document.getElementById('score-summary-inline');

        const wrongNums = computeWrongNumbers();

        if (state.submitted) {
            const total = qs.length;
            const correctCount = total - wrongNums.length;
            if (submitBtn) submitBtn.classList.add('hidden');
            if (resetBtn) resetBtn.classList.remove('hidden');
            if (statusBadge) {
                statusBadge.textContent = 'XEM LẠI';
                statusBadge.className = 'px-2 py-0.5 rounded-full text-[11px] font-extrabold bg-emerald-50 text-emerald-800 border border-emerald-200';
            }
            if (scoreInline) {
                scoreInline.textContent = `· ${correctCount}/${total} câu đúng`;
            }
            if (wrongNums.length > 0) {
                if (nextWrongBtn) nextWrongBtn.classList.remove('hidden');
                if (wrongBadge) wrongBadge.textContent = String(wrongNums.length);
                const unexplainedWrong = wrongNums.some((num) => {
                    const q = qs.find((x) => x.number === num);
                    return q && !q.explanation;
                });
                if (explainWrongBtn) {
                    explainWrongBtn.classList.toggle('hidden', !unexplainedWrong);
                }
            } else {
                if (nextWrongBtn) nextWrongBtn.classList.add('hidden');
                if (explainWrongBtn) explainWrongBtn.classList.add('hidden');
            }
        } else {
            if (submitBtn) submitBtn.classList.remove('hidden');
            if (resetBtn) resetBtn.classList.add('hidden');
            if (nextWrongBtn) nextWrongBtn.classList.add('hidden');
            if (explainWrongBtn) explainWrongBtn.classList.add('hidden');
            if (statusBadge) {
                statusBadge.textContent = passage.level || 'READING';
                statusBadge.className = 'px-2 py-0.5 rounded-full text-[11px] font-extrabold bg-[#eaf6f4] text-[#0a3d3b]';
            }
            if (scoreInline) {
                const answered = qs.filter((q) => (state.userAnswers[String(q.number)] || '').trim()).length;
                scoreInline.textContent = answered > 0 ? `· Đã trả lời ${answered}/${qs.length}` : '';
            }
        }
    }

    function renderExplanationBox(q, isCorrect) {
        const isLoading = state.explainingNums.has(q.number);
        const exp = q.explanation;
        const borderCls = isCorrect ? 'border-emerald-200 bg-emerald-50/35' : 'border-red-200 bg-red-50/35';
        const headerColor = isCorrect ? 'text-emerald-700' : 'text-red-700';
        const answerLabel = q.answer || (exp && exp.answer_verified) || '(AI sẽ phân tích)';

        let bodyHtml = '';
        if (isLoading) {
            bodyHtml = `
                <div class="rounded-xl bg-white border p-4 flex items-center gap-3 text-xs font-semibold ff-body" style="border-color: var(--ff-border);">
                    <span class="w-4 h-4 rounded-full border-2 border-[#1eb8a6] border-t-transparent animate-spin shrink-0"></span>
                    <span>Đang phân tích câu ${q.number} từng bước và tìm dẫn chứng trong bài...</span>
                </div>
            `;
        } else if (exp) {
            const keywordsHtml = (exp.keywords || []).length
                ? `<div class="flex flex-wrap gap-1.5 mt-1.5">
                    ${exp.keywords
                        .map(
                            (kw) =>
                                `<span class="px-2 py-0.5 rounded-md text-xs font-semibold bg-amber-100/90 text-amber-950">“${escapeHtml(kw)}”</span>`
                        )
                        .join('')}
                   </div>`
                : '';

            const stepsHtml = (exp.steps_vi || [])
                .map((st, idx) => {
                    const badge = `BƯỚC ${idx + 1}`;
                    const cleanTitle = String(st.step_title || '')
                        .replace(/^BƯỚC\s*\d+\s*[·:\-–]?\s*/i, '')
                        .trim();
                    const quoteBlock = st.quote
                        ? `<p class="mt-2 px-3 py-2 rounded-lg bg-amber-100/80 text-amber-950 text-[13px] font-medium leading-relaxed">“${escapeHtml(st.quote)}”</p>`
                        : '';
                    return `
                        <div class="space-y-1">
                            <div class="flex items-center gap-2 flex-wrap">
                                <span class="reading-step-badge">${badge}</span>
                                <span class="text-xs font-extrabold ff-heading">${escapeHtml(cleanTitle || st.step_title)}</span>
                            </div>
                            <p class="text-[13px] leading-relaxed ff-body pl-1">${escapeHtml(st.detail_vi)}</p>
                            ${idx === 0 ? keywordsHtml : ''}
                            ${quoteBlock}
                        </div>
                    `;
                })
                .join('');

            const fallbackQuote =
                exp.evidence_quote && !(exp.steps_vi || []).some((s) => s.quote)
                    ? `<div class="mt-2 px-3 py-2 rounded-lg bg-amber-100/80 text-amber-950 text-[13px] font-medium leading-relaxed">“${escapeHtml(exp.evidence_quote)}”</div>`
                    : '';

            const conclusionBlock = exp.conclusion_vi
                ? `<div class="pt-2.5 border-t text-[13px] font-semibold ff-heading" style="border-color: var(--ff-border);">
                        → ${escapeHtml(exp.conclusion_vi)}
                   </div>`
                : '';

            const locateBtn =
                exp.evidence_quote || exp.paragraph_index !== null
                    ? `<button type="button"
                               onclick="locateEvidence(${q.number})"
                               class="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full text-xs font-extrabold bg-amber-100 hover:bg-amber-200 text-amber-950 border border-amber-300 transition cursor-pointer">
                           📍 Vị trí trong bài ${exp.paragraph_label ? `(${escapeHtml(exp.paragraph_label)})` : ''}
                       </button>`
                    : '';

            bodyHtml = `
                <div class="rounded-xl bg-white border p-4 space-y-3.5" style="border-color: var(--ff-border);">
                    <p class="text-xs font-extrabold ff-heading">Cách làm từng bước</p>
                    <div class="space-y-3.5">
                        ${stepsHtml}
                        ${fallbackQuote}
                    </div>
                    ${conclusionBlock}
                    <div class="flex flex-wrap items-center justify-between gap-2 pt-2">
                        ${locateBtn}
                        <button type="button"
                                onclick="explainQuestion(${q.number}, true)"
                                class="text-[11px] font-semibold ff-muted hover:text-[#0a3d3b] cursor-pointer">
                            ↻ Phân tích lại
                        </button>
                    </div>
                </div>
            `;
        } else {
            bodyHtml = `
                <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
                    <span class="text-xs ff-muted">Chưa có giải thích chi tiết cho câu này.</span>
                    <button type="button"
                            onclick="explainQuestion(${q.number}, false)"
                            class="inline-flex items-center gap-1.5 px-4 py-2 rounded-full text-xs font-extrabold bg-[#0a3d3b] hover:bg-[#0f4f4c] text-white transition cursor-pointer">
                        ✨ Chữa kỹ từng bước bằng AI
                    </button>
                </div>
            `;
        }

        return `
            <div class="mt-3 rounded-2xl border p-3.5 space-y-2.5 ${borderCls}">
                <div class="flex flex-wrap items-center justify-between gap-2">
                    <span class="text-xs font-extrabold ${headerColor}">
                        ${isCorrect ? '✓ Chính xác' : '✗ Chưa đúng'} · Đáp án: ${escapeHtml(answerLabel)}
                    </span>
                </div>
                ${bodyHtml}
            </div>
        `;
    }

    function renderQuestionCard(q) {
        const userVal = state.userAnswers[String(q.number)] || '';
        const isCorrect = state.submitted && isCorrectAnswer(q.answer, userVal);
        const showExplain =
            state.submitted || state.expandedExplainNums.has(q.number) || state.explainingNums.has(q.number);

        let badgeCls = 'bg-[#0a3d3b] text-white';
        if (state.submitted) {
            badgeCls = isCorrect ? 'bg-emerald-600 text-white' : 'bg-red-600 text-white';
        }

        let controlHtml = '';

        if (q.kind === 'tfng') {
            const opts = (q.options && q.options.length ? q.options : ['TRUE', 'FALSE', 'NOT GIVEN']);
            controlHtml = `
                <div class="flex flex-wrap gap-2 mt-3">
                    ${opts
                        .map((opt) => {
                            const selected = normalizeAns(userVal) === normalizeAns(opt);
                            const isOfficial = state.submitted && isCorrectAnswer(q.answer, opt);
                            let cls = 'bg-white border-[#dce5e3] text-[#0a3d3b] hover:border-[#1eb8a6]';
                            if (state.submitted) {
                                if (selected && isCorrect) {
                                    cls = 'bg-emerald-100 border-emerald-500 text-emerald-900 font-extrabold';
                                } else if (selected && !isCorrect) {
                                    cls = 'bg-red-100 border-red-400 text-red-800 line-through font-extrabold';
                                } else if (isOfficial) {
                                    cls = 'bg-emerald-50 border-emerald-500 border-dashed text-emerald-800 font-extrabold';
                                } else {
                                    cls = 'bg-white/60 border-[#e5ebe9] text-[#7d8c8b]';
                                }
                            } else if (selected) {
                                cls = 'bg-[#0a3d3b] border-[#0a3d3b] text-white font-extrabold';
                            }
                            return `
                                <button type="button"
                                        ${state.submitted ? 'disabled' : ''}
                                        onclick="selectAnswer(${q.number}, '${escapeHtml(opt).replace(/'/g, "\\'")}')"
                                        class="px-4 py-2 rounded-xl border-[1.5px] text-xs font-bold tracking-wide transition ${state.submitted ? 'cursor-default' : 'cursor-pointer'} ${cls}">
                                    ${escapeHtml(opt)}
                                </button>
                            `;
                        })
                        .join('')}
                </div>
            `;
        } else if (q.kind === 'select') {
            const opts = q.options || ['A', 'B', 'C', 'D', 'E', 'F'];
            controlHtml = `
                <div class="flex flex-wrap gap-1.5 mt-3">
                    ${opts
                        .map((opt) => {
                            const selected = normalizeAns(userVal) === normalizeAns(opt);
                            const isOfficial = state.submitted && isCorrectAnswer(q.answer, opt);
                            let cls = 'bg-white border-[#dce5e3] text-[#0a3d3b] hover:border-[#1eb8a6]';
                            if (state.submitted) {
                                if (selected && isCorrect) {
                                    cls = 'bg-emerald-100 border-emerald-500 text-emerald-900 font-extrabold';
                                } else if (selected && !isCorrect) {
                                    cls = 'bg-red-100 border-red-400 text-red-800 font-extrabold';
                                } else if (isOfficial) {
                                    cls = 'bg-emerald-50 border-emerald-500 border-dashed text-emerald-800 font-extrabold';
                                } else {
                                    cls = 'bg-white/60 border-[#e5ebe9] text-[#7d8c8b]';
                                }
                            } else if (selected) {
                                cls = 'bg-[#0a3d3b] border-[#0a3d3b] text-white font-extrabold';
                            }
                            return `
                                <button type="button"
                                        ${state.submitted ? 'disabled' : ''}
                                        onclick="selectAnswer(${q.number}, '${escapeHtml(opt).replace(/'/g, "\\'")}')"
                                        class="min-w-[2.4rem] px-3 py-1.5 rounded-xl border-[1.5px] text-xs font-bold transition ${state.submitted ? 'cursor-default' : 'cursor-pointer'} ${cls}">
                                    ${escapeHtml(opt)}
                                </button>
                            `;
                        })
                        .join('')}
                </div>
            `;
        } else if (q.kind === 'mcq') {
            const opts = q.options || [];
            controlHtml = `
                <div class="space-y-2 mt-3">
                    ${opts
                        .map((opt, idx) => {
                            const letter = String.fromCharCode(65 + idx);
                            const selected = normalizeAns(userVal) === normalizeAns(letter);
                            const isOfficial = state.submitted && isCorrectAnswer(q.answer, letter);
                            let cls = 'bg-white border-[#dce5e3] text-[#0a3d3b] hover:border-[#1eb8a6]';
                            if (state.submitted) {
                                if (selected && isCorrect) {
                                    cls = 'bg-emerald-50 border-emerald-500 text-emerald-900';
                                } else if (selected && !isCorrect) {
                                    cls = 'bg-red-50 border-red-400 text-red-800';
                                } else if (isOfficial) {
                                    cls = 'bg-emerald-50 border-emerald-500 border-dashed text-emerald-900';
                                } else {
                                    cls = 'bg-white/60 border-[#e5ebe9] text-[#7d8c8b]';
                                }
                            } else if (selected) {
                                cls = 'bg-[#eaf6f4] border-[#1eb8a6] text-[#0a3d3b]';
                            }
                            return `
                                <button type="button"
                                        ${state.submitted ? 'disabled' : ''}
                                        onclick="selectAnswer(${q.number}, '${letter}')"
                                        class="w-full text-left flex items-start gap-2.5 px-3.5 py-2.5 rounded-xl border-[1.5px] text-sm transition ${state.submitted ? 'cursor-default' : 'cursor-pointer'} ${cls}">
                                    <span class="w-6 h-6 shrink-0 rounded-full flex items-center justify-center text-xs font-extrabold ${selected ? 'bg-[#0a3d3b] text-white' : 'bg-[#f1f4f3] text-[#0a3d3b]'}">
                                        ${letter}
                                    </span>
                                    <span class="leading-snug">${escapeHtml(opt)}</span>
                                </button>
                            `;
                        })
                        .join('')}
                </div>
            `;
        } else {
            // Fill-in-the-blank
            if (state.submitted) {
                const userBadge = userVal
                    ? `<span class="px-2.5 py-1 rounded-lg text-xs font-extrabold ${isCorrect ? 'bg-emerald-100 text-emerald-800' : 'bg-red-100 text-red-700 underline decoration-red-400'}">${escapeHtml(userVal)}</span>`
                    : `<span class="px-2.5 py-1 rounded-lg text-xs font-semibold bg-red-50 text-red-500 italic">(bỏ trống)</span>`;
                const expectedPill = !isCorrect
                    ? `<span class="px-2.5 py-1 rounded-lg text-xs font-extrabold bg-emerald-50 border border-emerald-300 text-emerald-800">→ ${escapeHtml(q.answer || '...')}</span>`
                    : '';
                controlHtml = `
                    <div class="flex flex-wrap items-center gap-2 mt-3">
                        ${userBadge}
                        ${expectedPill}
                    </div>
                `;
            } else {
                controlHtml = `
                    <div class="mt-3">
                        <input type="text"
                               id="q-input-${q.number}"
                               value="${escapeHtml(userVal)}"
                               oninput="updateFillAnswer(${q.number}, this.value)"
                               placeholder="Nhập câu trả lời từ bài đọc..."
                               class="ff-input w-full sm:max-w-sm px-3.5 py-2 text-sm font-semibold" />
                    </div>
                `;
            }
        }

        const preSubmitExplainBtn = !state.submitted && !showExplain
            ? `<button type="button"
                       onclick="explainQuestion(${q.number}, false)"
                       class="mt-2.5 text-[11px] font-bold text-[#1eb8a6] hover:text-[#0a3d3b] transition cursor-pointer">
                   💡 Xem phân tích & vị trí dẫn chứng
               </button>`
            : '';

        return `
            <div id="q-card-${q.number}" class="rounded-2xl border p-4 transition-all bg-white" style="border-color: var(--ff-border);">
                <div class="flex items-start gap-3">
                    <span class="w-7 h-7 shrink-0 rounded-lg flex items-center justify-center text-xs font-extrabold ${badgeCls}">
                        ${q.number}
                    </span>
                    <div class="flex-1 min-w-0">
                        <p class="text-[14.5px] font-semibold ff-heading leading-relaxed">${escapeHtml(q.prompt)}</p>
                        ${controlHtml}
                        ${preSubmitExplainBtn}
                        ${showExplain ? renderExplanationBox(q, isCorrect) : ''}
                    </div>
                </div>
            </div>
        `;
    }

    function renderQuestions() {
        const container = document.getElementById('questions-container');
        if (!container) return;

        container.innerHTML = state.groups
            .map((g) => {
                const instructionHtml = g.instruction
                    ? `<div class="rounded-2xl bg-[#f7f9f8] border px-4 py-3 text-xs leading-relaxed ff-body" style="border-color: var(--ff-border);">
                           ${escapeHtml(g.instruction)}
                       </div>`
                    : '';
                return `
                    <div class="space-y-4">
                        <div class="space-y-2.5">
                            <h2 class="text-xl font-extrabold ff-heading">${escapeHtml(g.title)}</h2>
                            ${instructionHtml}
                        </div>
                        <div class="space-y-3.5">
                            ${(g.questions || []).map(renderQuestionCard).join('')}
                        </div>
                    </div>
                `;
            })
            .join('');
    }

    function renderAll() {
        renderTopBar();
        renderPassage();
        renderQuestions();
    }

    // ---- User Interactions ----

    window.selectAnswer = function (qNum, value) {
        if (state.submitted) return;
        state.userAnswers[String(qNum)] = value;
        renderTopBar();
        renderQuestions();
    };

    window.updateFillAnswer = function (qNum, value) {
        if (state.submitted) return;
        state.userAnswers[String(qNum)] = value;
        renderTopBar();
    };

    window.scrollToQuestion = function (qNum) {
        const card = document.getElementById(`q-card-${qNum}`);
        if (!card) return;
        card.scrollIntoView({ behavior: 'smooth', block: 'center' });
        card.classList.add('ring-2', 'ring-[#1eb8a6]');
        setTimeout(() => card.classList.remove('ring-2', 'ring-[#1eb8a6]'), 1200);
    };

    window.jumpToNextWrong = function () {
        const wrong = computeWrongNumbers();
        if (!wrong.length) return;
        state.wrongCursor = (state.wrongCursor + 1) % wrong.length;
        window.scrollToQuestion(wrong[state.wrongCursor]);
    };

    window.locateEvidence = function (qNum) {
        const q = allQuestions().find((x) => x.number === qNum);
        if (!q || !q.explanation) return;
        const exp = q.explanation;

        let pIdx = exp.paragraph_index;
        if ((pIdx === null || pIdx === undefined) && exp.evidence_quote) {
            const needle = exp.evidence_quote.trim().toLowerCase().slice(0, 35);
            const foundIdx = state.paragraphs.findIndex((p) => p.toLowerCase().includes(needle));
            if (foundIdx !== -1) pIdx = foundIdx;
        }

        state.activeEvidence = {
            paragraphIndex: pIdx,
            quote: exp.evidence_quote || '',
            questionNumber: qNum,
        };
        renderPassage();

        const targetEl =
            document.getElementById('active-evidence-mark') ||
            (pIdx !== null && pIdx !== undefined ? document.getElementById(`reading-para-${pIdx}`) : null);
        if (targetEl) {
            targetEl.scrollIntoView({ behavior: 'smooth', block: 'center' });
        }
    };

    window.submitReadingAnswers = async function () {
        const btn = document.getElementById('btn-submit-reading');
        if (btn) {
            btn.disabled = true;
            btn.textContent = 'Đang chấm bài...';
        }

        try {
            const resp = await fetch(`/reading/${state.id}/submit`, {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ answers: state.userAnswers }),
            });
            const data = await resp.json();
            if (!resp.ok) {
                alert(data.error || 'Không thể nộp bài lúc này.');
                return;
            }

            // Update answers & explanations if AI filled missing answers
            const resMap = new Map((data.results || []).map((r) => [r.number, r]));
            for (const q of allQuestions()) {
                const r = resMap.get(q.number);
                if (r) {
                    if (r.expected) q.answer = r.expected;
                    if (r.explanation) q.explanation = r.explanation;
                }
            }
            state.submitted = true;
            state.score = data.score;
            state.wrongCursor = -1;
            renderAll();
        } catch (err) {
            alert('Lỗi kết nối khi nộp bài: ' + err.message);
        } finally {
            if (btn) {
                btn.disabled = false;
                btn.textContent = 'Nộp bài';
            }
        }
    };

    window.resetReadingAttempt = async function () {
        if (!confirm('Làm lại bài đọc này từ đầu?')) return;
        try {
            await fetch(`/reading/${state.id}/reset`, { method: 'POST' });
            state.userAnswers = {};
            state.submitted = false;
            state.score = null;
            state.expandedExplainNums.clear();
            state.activeEvidence = null;
            state.wrongCursor = -1;
            renderAll();
        } catch (err) {
            alert('Không thể đặt lại bài làm: ' + err.message);
        }
    };

    window.explainQuestion = async function (qNum, force) {
        if (state.explainingNums.has(qNum)) return;
        state.explainingNums.add(qNum);
        state.expandedExplainNums.add(qNum);
        renderQuestions();

        try {
            const resp = await fetch(`/reading/${state.id}/explain`, {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ question_number: qNum, force: Boolean(force) }),
            });
            const data = await resp.json();
            if (!resp.ok) {
                alert(data.error || 'Không thể phân tích câu hỏi này.');
                return;
            }
            const q = allQuestions().find((x) => x.number === qNum);
            if (q) {
                if (data.answer) q.answer = data.answer;
                if (data.explanation) q.explanation = data.explanation;
            }
            state.explainingNums.delete(qNum);
            renderAll();
            window.locateEvidence(qNum);
        } catch (err) {
            alert('Lỗi kết nối khi gọi AI phân tích: ' + err.message);
        } finally {
            state.explainingNums.delete(qNum);
            renderQuestions();
            renderTopBar();
        }
    };

    window.explainAllWrongQuestions = async function () {
        const wrong = computeWrongNumbers().filter((num) => {
            const q = allQuestions().find((x) => x.number === num);
            return q && !q.explanation;
        });
        if (!wrong.length) return;

        const btn = document.getElementById('btn-explain-wrong');
        if (btn) btn.disabled = true;

        for (let i = 0; i < wrong.length; i++) {
            const num = wrong[i];
            if (btn) btn.textContent = `Đang phân tích ${i + 1}/${wrong.length}...`;
            await window.explainQuestion(num, false);
        }

        if (btn) {
            btn.disabled = false;
            btn.textContent = '✨ Phân tích câu sai';
        }
        renderTopBar();
    };

    window.togglePassageTranslation = async function () {
        const btn = document.getElementById('btn-toggle-translate');
        if (state.showTranslation) {
            state.showTranslation = false;
            if (btn) btn.className = 'ff-pill-secondary px-3.5 py-1.5 text-xs cursor-pointer';
            renderPassage();
            return;
        }

        if (state.translations.length === state.paragraphs.length && state.translations.length > 0) {
            state.showTranslation = true;
            if (btn) btn.className = 'ff-pill-primary px-3.5 py-1.5 text-xs cursor-pointer';
            renderPassage();
            return;
        }

        if (state.translating) return;
        state.translating = true;
        if (btn) {
            btn.disabled = true;
            btn.textContent = 'Đang dịch...';
        }

        try {
            const resp = await fetch(`/reading/${state.id}/translate`, { method: 'POST' });
            const data = await resp.json();
            if (!resp.ok) {
                alert(data.error || 'Không thể dịch bài đọc.');
                return;
            }
            state.translations = data.translations || [];
            state.showTranslation = true;
            if (btn) btn.className = 'ff-pill-primary px-3.5 py-1.5 text-xs cursor-pointer';
            renderPassage();
        } catch (err) {
            alert('Lỗi khi dịch bài đọc: ' + err.message);
        } finally {
            state.translating = false;
            if (btn) {
                btn.disabled = false;
                btn.textContent = '文A Bản dịch';
            }
        }
    };

    // ---- User Highlighter Tool ("Bút tô") ----
    window.toggleHighlighterMode = function () {
        state.highlighterOn = !state.highlighterOn;
        const btn = document.getElementById('btn-highlighter');
        const hint = document.getElementById('highlighter-hint');
        const lookupHint = document.getElementById('lookup-hint');
        if (btn) {
            btn.className = state.highlighterOn
                ? 'px-3.5 py-2 rounded-full text-xs font-extrabold bg-amber-100 border border-amber-400 text-amber-950 cursor-pointer transition'
                : 'ff-pill-secondary px-3.5 py-2 text-xs cursor-pointer';
        }
        if (hint) hint.classList.toggle('hidden', !state.highlighterOn);
        if (lookupHint) lookupHint.classList.toggle('hidden', state.highlighterOn);
        if (state.highlighterOn) closeVocabPopover();
    };

    window.clearAllHighlights = function () {
        const marks = document.querySelectorAll('#passage-paragraphs mark.reading-user-mark');
        marks.forEach((m) => {
            const textNode = document.createTextNode(m.textContent || '');
            m.replaceWith(textNode);
        });
        const clearBtn = document.getElementById('btn-clear-highlights');
        if (clearBtn) clearBtn.classList.add('hidden');
    };

    // ---- Contextual Word Lookup & Save-to-My-Deck Popover ----
    const popoverEl = document.getElementById('vocab-lookup-popover');
    let lookupRequestSeq = 0;

    function posLabelVi(pos) {
        const map = {
            noun: 'Danh từ',
            n: 'Danh từ',
            verb: 'Động từ',
            v: 'Động từ',
            adj: 'Tính từ',
            adjective: 'Tính từ',
            adv: 'Trạng từ',
            adverb: 'Trạng từ',
            'phrasal verb': 'Cụm động từ',
            idiom: 'Thành ngữ',
            phrase: 'Cụm từ',
            prep: 'Giới từ',
            preposition: 'Giới từ',
            conjunction: 'Liên từ',
        };
        return map[String(pos || '').trim().toLowerCase()] || 'Từ vựng';
    }

    function closeVocabPopover() {
        if (popoverEl) popoverEl.classList.add('hidden');
        state.currentLookup = null;
    }
    window.closeVocabPopover = closeVocabPopover;

    function positionPopover(rect) {
        if (!popoverEl || !rect) return;
        popoverEl.classList.remove('hidden');
        const popW = popoverEl.offsetWidth || 360;
        const popH = popoverEl.offsetHeight || 260;
        const margin = 12;

        let left = rect.left + rect.width / 2 - popW / 2;
        left = Math.max(margin, Math.min(left, window.innerWidth - popW - margin));

        let top = rect.bottom + 10;
        if (top + popH > window.innerHeight - margin) {
            top = Math.max(margin, rect.top - popH - 10);
        }

        popoverEl.style.left = `${Math.round(left)}px`;
        popoverEl.style.top = `${Math.round(top)}px`;
    }

    function extractSentenceContext(range, selectedText) {
        let node = range.commonAncestorContainer;
        if (node.nodeType === Node.TEXT_NODE) node = node.parentElement;
        const block = node ? node.closest('p, .reading-para-text, .reading-para-block') : null;
        const fullText = (block ? block.textContent : '') || '';
        if (!fullText) return selectedText;
        const idx = fullText.toLowerCase().indexOf(selectedText.toLowerCase());
        if (idx === -1) return fullText.slice(0, 260);

        // Expand backward & forward to sentence boundaries
        let start = fullText.lastIndexOf('.', idx);
        let qStart = fullText.lastIndexOf('?', idx);
        let eStart = fullText.lastIndexOf('!', idx);
        start = Math.max(start, qStart, eStart);
        start = start === -1 ? 0 : start + 1;

        const nextEndCandidates = [
            fullText.indexOf('.', idx + selectedText.length),
            fullText.indexOf('?', idx + selectedText.length),
            fullText.indexOf('!', idx + selectedText.length),
        ].filter((n) => n !== -1);
        const end = nextEndCandidates.length ? Math.min(...nextEndCandidates) + 1 : fullText.length;

        return fullText.slice(start, end).replace(/\s+/g, ' ').trim().slice(0, 320);
    }

    function renderPopoverLoading(word, rect) {
        if (!popoverEl) return;
        popoverEl.innerHTML = `
            <div class="flex items-center justify-between gap-2">
                <span class="text-sm font-extrabold ff-heading truncate">${escapeHtml(word)}</span>
                <button type="button" onclick="closeVocabPopover()" class="w-7 h-7 rounded-full hover:bg-[#f1f4f3] flex items-center justify-center ff-muted cursor-pointer" title="Đóng">✕</button>
            </div>
            <div class="flex items-center gap-2.5 py-2 text-xs font-semibold ff-body">
                <span class="w-4 h-4 rounded-full border-2 border-[#1eb8a6] border-t-transparent animate-spin shrink-0"></span>
                <span>Đang tra nghĩa theo ngữ cảnh bài đọc...</span>
            </div>
        `;
        positionPopover(rect);
    }

    function renderPopoverError(word, message, rect) {
        if (!popoverEl) return;
        popoverEl.innerHTML = `
            <div class="flex items-center justify-between gap-2">
                <span class="text-sm font-extrabold ff-heading truncate">${escapeHtml(word)}</span>
                <button type="button" onclick="closeVocabPopover()" class="w-7 h-7 rounded-full hover:bg-[#f1f4f3] flex items-center justify-center ff-muted cursor-pointer">✕</button>
            </div>
            <p class="text-xs font-medium text-red-600 bg-red-50 border border-red-200 rounded-xl px-3 py-2">
                ${escapeHtml(message)}
            </p>
        `;
        positionPopover(rect);
    }

    function renderPopoverResult(res, rect, saveFeedback) {
        if (!popoverEl) return;
        state.currentLookup = res;

        const deckOptions = state.customDecks.length
            ? state.customDecks
                  .map(
                      (d) =>
                          `<option value="${escapeHtml(d.id)}" ${d.id === state.selectedDeckId ? 'selected' : ''}>${escapeHtml(d.name)}</option>`
                  )
                  .join('')
            : `<option value="">Từ vựng đã lưu (tự tạo)</option>`;

        const deckKey = `${state.selectedDeckId || '__default__'}::${res.word.toLowerCase()}`;
        const alreadySaved = state.savedWordKeys.has(deckKey);

        const posTag = posLabelVi(res.part_of_speech);
        const origBadge =
            res.original && res.original.toLowerCase() !== res.word.toLowerCase()
                ? `<span class="text-[11px] ff-muted font-medium">(${escapeHtml(res.original)})</span>`
                : '';

        const generalLine = res.general_meaning_vi
            ? `<p class="text-xs ff-muted mt-1">Nghĩa khác: ${escapeHtml(res.general_meaning_vi)}</p>`
            : '';

        const defEnLine = res.definition_en
            ? `<p class="text-xs ff-body leading-relaxed">${escapeHtml(res.definition_en)}</p>`
            : '';

        const exampleBlock = res.example_en
            ? `<div class="rounded-xl bg-[#faf9f6] border px-3 py-2 space-y-0.5" style="border-color: var(--ff-border);">
                   <p class="text-xs font-semibold ff-heading leading-relaxed">${escapeHtml(res.example_en)}</p>
                   ${res.example_vi ? `<p class="text-[11.5px] ff-body leading-relaxed">${escapeHtml(res.example_vi)}</p>` : ''}
               </div>`
            : '';

        const feedbackBlock = saveFeedback
            ? `<p class="text-xs font-bold ${saveFeedback.ok ? 'text-emerald-700 bg-emerald-50 border-emerald-200' : 'text-red-600 bg-red-50 border-red-200'} border rounded-xl px-3 py-1.5">
                   ${escapeHtml(saveFeedback.text)}
               </p>`
            : '';

        const safeWordJs = escapeHtml(res.word).replace(/'/g, "\\'");

        popoverEl.innerHTML = `
            <div class="flex items-start justify-between gap-2">
                <div class="min-w-0">
                    <div class="flex items-center gap-2 flex-wrap">
                        <span class="text-lg font-extrabold ff-heading leading-tight">${escapeHtml(res.word)}</span>
                        ${origBadge}
                        <button type="button"
                                onclick="if (typeof window.speakWord === 'function') window.speakWord('${safeWordJs}')"
                                class="w-7 h-7 rounded-full bg-[#eaf6f4] hover:bg-[#d5efea] text-[#0a3d3b] flex items-center justify-center text-xs transition cursor-pointer shrink-0"
                                title="Nghe phát âm">
                            🔊
                        </button>
                    </div>
                    <div class="flex items-center gap-2 mt-1 flex-wrap">
                        ${res.phonetic ? `<span class="text-xs font-mono ff-muted">${escapeHtml(res.phonetic)}</span>` : ''}
                        <span class="px-2 py-0.5 rounded-full text-[10.5px] font-bold bg-[#eaf6f4] text-[#0a3d3b]">${escapeHtml(posTag)}</span>
                    </div>
                </div>
                <button type="button"
                        onclick="closeVocabPopover()"
                        class="w-7 h-7 rounded-full hover:bg-[#f1f4f3] flex items-center justify-center ff-muted cursor-pointer shrink-0"
                        title="Đóng (Esc)">✕</button>
            </div>

            <div class="rounded-xl bg-[#eaf6f4]/75 border border-[#cdeae5] px-3 py-2">
                <p class="text-sm font-extrabold text-[#0a3d3b] leading-snug">${escapeHtml(res.meaning_vi)}</p>
                ${generalLine}
            </div>

            ${defEnLine}
            ${exampleBlock}

            <div class="pt-2.5 border-t space-y-2" style="border-color: var(--ff-border);">
                <div class="flex items-center gap-2">
                    <select id="vocab-deck-select"
                            onchange="onChangeLookupDeck(this.value)"
                            class="ff-input flex-1 min-w-0 px-2.5 py-1.5 text-xs font-semibold rounded-xl">
                        ${deckOptions}
                    </select>
                    <button type="button"
                            id="btn-save-lookup-word"
                            onclick="saveCurrentLookupWord()"
                            class="${alreadySaved ? 'bg-emerald-600 hover:bg-emerald-700 text-white rounded-full font-bold' : 'ff-pill-primary'} px-3.5 py-1.5 text-xs shrink-0 cursor-pointer transition">
                        ${alreadySaved ? '✓ Đã lưu' : '+ Lưu vào bộ từ'}
                    </button>
                </div>
                ${feedbackBlock}
            </div>
        `;

        if (rect) positionPopover(rect);
    }

    window.onChangeLookupDeck = function (deckId) {
        state.selectedDeckId = deckId;
        if (state.currentLookup) {
            renderPopoverResult(state.currentLookup, null, null);
        }
    };

    window.saveCurrentLookupWord = async function () {
        const res = state.currentLookup;
        if (!res) return;
        const btn = document.getElementById('btn-save-lookup-word');
        if (btn) {
            btn.disabled = true;
            btn.textContent = 'Đang lưu...';
        }

        try {
            const resp = await fetch('/reading/vocab/save', {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({
                    deck_id: state.selectedDeckId || '',
                    word: res.word,
                    phonetic: res.phonetic || '',
                    part_of_speech: res.part_of_speech || 'phrase',
                    meaning: res.meaning_vi,
                    example: res.example_en || '',
                    example_translation: res.example_vi || '',
                    notes: res.definition_en || '',
                }),
            });
            const data = await resp.json();
            if (!resp.ok) {
                renderPopoverResult(res, null, { ok: false, text: data.error || 'Không thể lưu từ.' });
                return;
            }
            if (Array.isArray(data.custom_decks)) {
                state.customDecks = data.custom_decks;
            }
            if (data.deck_id) {
                state.selectedDeckId = data.deck_id;
            }
            const deckKey = `${state.selectedDeckId || '__default__'}::${res.word.toLowerCase()}`;
            state.savedWordKeys.add(deckKey);
            renderPopoverResult(res, null, { ok: true, text: `✓ ${data.message}` });
        } catch (err) {
            renderPopoverResult(res, null, { ok: false, text: 'Lỗi kết nối khi lưu từ: ' + err.message });
        }
    };

    async function triggerWordLookup(rawSelected, range) {
        const cleaned = String(rawSelected || '')
            .trim()
            .replace(/^[^a-zA-Z0-9]+|[^a-zA-Z0-9]+$/g, '')
            .replace(/\s+/g, ' ');
        if (!cleaned || cleaned.length < 2 || cleaned.length > 75) return;
        if (cleaned.split(' ').length > 7) return;
        // Must contain at least one English letter
        if (!/[a-zA-Z]/.test(cleaned)) return;

        const rect = range.getBoundingClientRect();
        if (!rect || (rect.width === 0 && rect.height === 0)) return;

        const context = extractSentenceContext(range, cleaned);
        const cacheKey = `${cleaned.toLowerCase()}||${context.slice(0, 90).toLowerCase()}`;
        if (state.lookupCache.has(cacheKey)) {
            renderPopoverResult(state.lookupCache.get(cacheKey), rect, null);
            return;
        }

        const seq = ++lookupRequestSeq;
        renderPopoverLoading(cleaned, rect);

        try {
            const resp = await fetch('/reading/vocab/lookup', {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({
                    text: cleaned,
                    context,
                    passage_title: state.title,
                }),
            });
            const data = await resp.json();
            if (seq !== lookupRequestSeq) return; // superseded by newer selection
            if (!resp.ok) {
                renderPopoverError(cleaned, data.error || 'Không thể tra nghĩa từ này.', rect);
                return;
            }
            state.lookupCache.set(cacheKey, data);
            renderPopoverResult(data, rect, null);
        } catch (err) {
            if (seq !== lookupRequestSeq) return;
            renderPopoverError(cleaned, 'Lỗi kết nối khi tra từ: ' + err.message, rect);
        }
    }

    const passagePane = document.getElementById('passage-pane');
    const passageContainer = document.getElementById('passage-paragraphs');
    if (passageContainer) {
        passageContainer.addEventListener('mouseup', () => {
            const sel = window.getSelection();
            if (!sel || sel.isCollapsed || sel.rangeCount === 0) return;
            const text = sel.toString().trim();
            if (!text) return;

            const range = sel.getRangeAt(0);
            if (!passageContainer.contains(range.commonAncestorContainer)) return;

            if (state.highlighterOn) {
                try {
                    const mark = document.createElement('mark');
                    mark.className = 'reading-user-mark';
                    mark.title = 'Bấm để bỏ tô';
                    range.surroundContents(mark);
                    sel.removeAllRanges();
                    const clearBtn = document.getElementById('btn-clear-highlights');
                    if (clearBtn) clearBtn.classList.remove('hidden');
                } catch (_) {
                    // Selection spans across multiple block nodes; ignore gracefully
                }
                return;
            }

            // Highlighter is OFF -> lookup selected word/phrase in context!
            // Ignore clicks inside Vietnamese translation blocks
            const parentEl =
                range.commonAncestorContainer.nodeType === Node.TEXT_NODE
                    ? range.commonAncestorContainer.parentElement
                    : range.commonAncestorContainer;
            if (parentEl && !parentEl.closest('.reading-para-text')) return;

            triggerWordLookup(text, range);
        });

        passageContainer.addEventListener('click', (e) => {
            const mark = e.target.closest('mark.reading-user-mark');
            if (!mark) return;
            const textNode = document.createTextNode(mark.textContent || '');
            mark.replaceWith(textNode);
            const remaining = document.querySelectorAll('#passage-paragraphs mark.reading-user-mark').length;
            const clearBtn = document.getElementById('btn-clear-highlights');
            if (clearBtn && remaining === 0) clearBtn.classList.add('hidden');
        });
    }

    // Close popover when clicking outside or pressing Escape
    document.addEventListener('mousedown', (e) => {
        if (!popoverEl || popoverEl.classList.contains('hidden')) return;
        if (popoverEl.contains(e.target)) return;
        if (passagePane && passagePane.contains(e.target)) {
            // Let mouseup start a new selection cleanly; close old popover on fresh click
            closeVocabPopover();
            return;
        }
        closeVocabPopover();
    });

    document.addEventListener('keydown', (e) => {
        if (e.key === 'Escape') closeVocabPopover();
    });

    // Initial render
    renderAll();
})();
