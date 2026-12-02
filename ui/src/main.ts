import { mount } from 'svelte';
import App from './App.svelte';
import './style.css';
import './conversation.css';
import { applyTheme, getSavedTheme } from './lib/themes';

applyTheme(getSavedTheme());
mount(App, { target: document.getElementById('app')! });
