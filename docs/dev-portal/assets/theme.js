'use strict';
(()=>{
 const root=document.documentElement;
 root.classList.add('js');
 let pref;try{pref=localStorage.getItem('proverka-book-theme')}catch{}
 if(pref==='dark'||pref==='light')root.dataset.theme=pref;
 else if(root.hasAttribute('data-cover'))root.dataset.theme='light';
})();
