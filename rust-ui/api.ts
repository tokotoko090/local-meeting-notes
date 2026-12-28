// Only the local Tauri webview has access to this bridge.
export type Settings = {output_root:string;model:string;transcribe_device:string;prompt_template:string}
export type Meeting = {folder:string;transcript:string;prompt:string;has_audio:boolean}
export type UpdateAction = 'check'|'download'|'schedule'
type UpdateStatus = {stable:false} | {
  stable:true;updateVersion:string|null;updateError:string|null
  autoUpdate:boolean;updateScheduled:boolean;updateProgress:number
  updateState:'idle'|'checking'|'latest'|'available'|'downloading'|'ready'|'error'
}
export type Status = UpdateStatus & {
  mac:boolean;version:string
  settings:Settings;default_template:string;ready:boolean;device:string
  devices:{mic:string[];system:string[]};levels:{mic:number;system:number;error:string|null}
  phase:'idle'|'setup'|'recording'|'stopping'|'confirming'|'transcribing';elapsed:number
  warnings:string[]
  progress:string;error:string;meeting:Meeting|null;monitoring:boolean
}
declare global {interface Window {__TAURI__:{core:{invoke:<T>(cmd:string, args?:Record<string,unknown>)=>Promise<T>}}}}
const call = <T=void>(cmd:string,args?:Record<string,unknown>)=>window.__TAURI__.core.invoke<T>(cmd,args)
export const api = {
 status:()=>call<Status>('status'),
 setup:(settings:Settings,autoUpdate?:boolean)=>call('setup_environment',{settings,autoUpdate}),
 save:(settings:Settings,autoUpdate?:boolean)=>call('save_settings',{settings,autoUpdate}),
 update:(action:UpdateAction)=>call('update_action',{action}),
 restart:()=>call('exit_app',{restart:true}),
 pick:()=>call<string|null>('pick_folder'),
 monitor:(mic:string,system:string)=>call('monitor',{mic,system}),
 unmonitor:()=>call('unmonitor'),
 refresh:()=>call('refresh'),
 record:(mic:string,system:string,auto:boolean)=>call('record',{mic,system,auto}),
 stop:()=>call('stop'),
 open:(folder:string)=>call<Meeting>('open_meeting',{folder}),
 transcribe:(folder:string)=>call('transcribe',{folder}),
 resolveMissing:(proceed:boolean)=>call('resolve_missing',{proceed}),
 savePrompt:(folder:string,prompt:string)=>call('save_prompt',{folder,prompt}),
 reveal:(folder:string)=>call('reveal',{folder}),
 copy:(text:string)=>call('copy_text',{text}),
 clear:()=>call('clear_result'),
 close:()=>call('exit_app'),
 minimize:()=>call('minimize')
}
