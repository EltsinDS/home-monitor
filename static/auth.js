'use strict';
(() => {
  // Remove the 0.2 file token from browser storage after upgrading.
  sessionStorage.removeItem('hm-file-token');
  const {t}=window.hm;const $=id=>document.getElementById(id);
  let state={required:true,authenticated:false,files:false,keys_configured:false},busy=false;
  const access={get state(){return state;},get canMonitor(){return !state.required||state.authenticated;},login,logout,refresh};window.hmAccess=access;
  function update(){const can=access.canMonitor;$('access-wall').hidden=can;$('dashboard').hidden=!can;
    $('session-action').hidden=!state.authenticated&&!state.keys_configured;$('session-action').textContent=state.authenticated?`${t(state.role)} · ${t('signOut')}`:t('signIn');
    if(!can){$('access-key').value='';$('session-action').hidden=true;}
    document.dispatchEvent(new CustomEvent('hm:access',{detail:state}));}
  async function refresh(){try{const r=await fetch('/api/auth/session',{cache:'no-store',signal:AbortSignal.timeout(10000)});if(!r.ok)throw Error(r.status);state=await r.json();update();return state;}catch{state={required:true,authenticated:false,files:false,keys_configured:false};update();$('access-error').textContent=t('sessionError');return state;}}
  async function login(token,remember=true){if(busy)return false;busy=true;try{const r=await fetch('/api/auth/login',{method:'POST',headers:{'Content-Type':'application/json','X-Home-Monitor-Request':'1'},body:JSON.stringify({token,remember}),signal:AbortSignal.timeout(10000)});if(!r.ok)throw Error(r.status);const next=await refresh();if(!next.authenticated)throw Error('session');return true;}catch{return false;}finally{busy=false;}}
  async function loginFromWall(){$('access-error').textContent='';const input=$('access-key');const okay=await login(input.value.trim(),$('access-remember').checked);input.value='';if(!okay)$('access-error').textContent=t('invalidKey');}
  async function logout(){try{await fetch('/api/auth/logout',{method:'POST',headers:{'X-Home-Monitor-Request':'1'},signal:AbortSignal.timeout(10000)});}finally{await refresh();}}
  $('access-login').addEventListener('click',loginFromWall);$('access-key').addEventListener('keydown',e=>{if(e.key==='Enter')loginFromWall();});$('session-action').addEventListener('click',()=>{if(state.authenticated)logout();else{location.hash='files';}});document.addEventListener('hm:language',()=>{$('session-action').textContent=state.authenticated?`${t(state.role)} · ${t('signOut')}`:t('signIn');});refresh();
})();
