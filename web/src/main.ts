import { mount } from 'svelte';
import './app.css';
import SessionGate from './SessionGate.svelte';

mount(SessionGate, {
  target: document.getElementById('app')!,
});
