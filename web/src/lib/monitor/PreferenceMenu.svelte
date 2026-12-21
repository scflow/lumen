<script lang="ts" generics="Value extends string">
  import { createElement as h } from 'react';
  import { Select, SelectContent, SelectItem, SelectLabel, SelectList, SelectTrigger, SelectValue } from '@ui-sdk/react/select';
  import { reactHost } from '../liquid-glass/reactHost';

  let {label,value,options,onChange,disabled=false,labelHidden=false}:{
    label:string;
    value:Value;
    options:ReadonlyArray<{value:Value;label:string}>;
    onChange:(value:Value)=>void;
    disabled?:boolean;
    labelHidden?:boolean;
  }=$props();

  // Keep the same keyboard, focus, portal and collision handling as GlassSelect.
  const control=$derived(h(Select,{
    value,disabled,
    onValueChange:(next:unknown)=>{
      const option=options.find(o=>o.value===next);
      if(option && option.value!==value)onChange(option.value);
    }
  },
    h(SelectLabel,{className:labelHidden?'sr-only':'preference-label'},label),
    h(SelectTrigger,{className:'preference-trigger',type:'button'},
      h(SelectValue),
      h('svg',{'aria-hidden':true,viewBox:'0 0 16 16',width:20,height:20,fill:'none',stroke:'currentColor',strokeWidth:1.6,strokeLinecap:'round',strokeLinejoin:'round'},
        h('path',{d:'M4.6 6 8 2.8 11.4 6M4.6 10 8 13.2 11.4 10'}))),
    h(SelectContent,{align:'end',alignItemWithTrigger:true,sideOffset:4,collisionPadding:8,className:'preference-popup'},
      h(SelectList,{className:'preference-list'},
        ...options.map(o=>h(SelectItem,{key:o.value,value:o.value,className:'preference-option'},o.label))))
  ));
</script>

<div class="preference-menu" class:compact={labelHidden} use:reactHost={control}></div>

<style>
  .preference-menu{display:flex;align-items:center;justify-content:space-between;gap:12px;min-width:0;min-height:34px;font-size:13px}
  .compact{max-width:100%;justify-content:flex-end}
  :global(.preference-label){font-weight:500;color:var(--ink);flex:none}
  :global(.preference-trigger){display:inline-flex;align-items:center;gap:9px;min-width:0;min-height:32px;border-radius:8px;color:var(--ink-secondary);cursor:pointer;font-weight:500}
  :global(.preference-trigger span){overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
  :global(.preference-trigger svg){flex:none;padding:3px;border-radius:50%;background:color-mix(in srgb,var(--ink) 9%,transparent);color:var(--ink)}
  :global(.preference-trigger:is(:hover,[aria-expanded=true]) svg){background:var(--accent);color:white}
  :global(.preference-trigger:disabled){cursor:default;color:var(--ink-muted)}
  :global(.preference-trigger:disabled svg){display:none}
  :global(.preference-popup){
    width:max-content;min-width:130px;max-width:calc(100vw - 20px);padding:4px;
    border:1px solid var(--border-strong);border-radius:12px;box-shadow:0 5px 20px #0002,0 1px 3px #0001;
    background:color-mix(in srgb,var(--surface) 94%,transparent);backdrop-filter:blur(18px);
    color:var(--ink);outline:0;font-size:13px;line-height:1.4;
  }
  :global(.preference-list){max-height:min(318px,55vh);overflow-y:auto;scrollbar-width:thin;overscroll-behavior:contain;outline:0}
  :global(.preference-option){position:relative;cursor:pointer;user-select:none;padding:6px 14px 6px 27px;border-radius:7px;outline:0;overflow-wrap:anywhere}
  :global(.preference-option[aria-selected=true]::before){content:'';position:absolute;left:10px;top:calc(50% - 6px);width:6px;height:10px;border:solid currentColor;border-width:0 1.7px 1.7px 0;transform:rotate(43deg)}
  :global(.preference-option[data-highlighted]){color:white;background:#076bd6}
  @media(prefers-reduced-transparency:reduce){:global(.preference-popup){background:var(--surface);backdrop-filter:none}}
</style>
