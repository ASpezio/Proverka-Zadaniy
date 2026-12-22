'use strict';
document.documentElement.classList.add('js');
try{const pref=localStorage.getItem('proverka-book-theme'); if(pref==='dark'||pref==='light') document.documentElement.dataset.theme=pref;}catch{}
